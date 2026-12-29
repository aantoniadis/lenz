<p align="center">
  <img src="docs/images/lenz-logo.png" alt="Lenz logo" width="128" height="128">
</p>

<h1 align="center">Lenz</h1>

<p align="center">Read and edit code, explore repositories, compare changes and resolve merges.</p>

![Lenz GUI comparing working-tree changes in a Rust project, with the changed files on the left and word-level highlights between the two sides](docs/images/gui-comparison.png)

A native code editor, diff viewer, git client and merge tool, built in Rust.
**Lenz Code** reads and edits code; **Lenz Diff** compares and merges; **Lenz SQL** runs SQL against
databases in Lenz Code's editor. All have native
windows and terminal adapters. The desktop apps use [GPUI](https://github.com/zed-industries/gpui);
the terminal uses [Ratatui](https://ratatui.rs) and has no GUI dependencies.

Lenz Code includes optional Vim editing and relative line numbers, offline JSON and XML formatting (Ctrl+Alt+L formats
the selected JSON or XML in any file), [project tabs](docs/code/README.md#project-tabs) that hold several projects in
one window as tabs or side by side, rich Markdown previews and explorer speed search;
[editor controls](docs/code/README.md#vim-editing-and-relative-line-numbers) lists the keys.
On Linux, the [integrated terminal](docs/code/terminal.md) adds independent shell tabs,
selected-draft paste and quoted file-path drops for SQL clients, scripts and terminal agents.

One `lenz` command opens all three, each a separate executable:

| Command | Opens |
|---|---|
| `lenz [file-or-folder]` | Lenz Code; with no path, the current folder |
| `lenz --tui [file-or-folder]` | Terminal Lenz Code |
| `lenz diff …` | Desktop Diff |
| `lenz diff --tui …` | Terminal Diff |
| `lenz sql [file.sql]` | Lenz SQL: consoles for SQLite, DuckDB, PostgreSQL and Redshift; see the [Lenz SQL guide](docs/sql.md) |
| `lenz sql --tui [file.sql]` | Terminal Lenz SQL |

`lenz-code`, `lenz-code-tui`, `lenz-diff`, `lenz-diff-tui`, `lenz-sql` and `lenz-sql-tui` run an app directly with the
same arguments. `diff` and `sql` are reserved after `lenz`: to open a file or folder named `sql`, use `lenz ./sql`.

**Upgrading from 0.0.1:** `lenz` now opens Lenz Code. Comparisons need the `diff` prefix
(`lenz diff left right`, `lenz diff log`, `lenz diff merge …`), `lenz-tui` is now `lenz diff --tui`
(or `lenz-diff-tui`), and git difftool and mergetool configurations change as shown in
[git difftool](#git-difftool) and [git mergetool](#git-mergetool).

**Status:** beta ([0.0.37](docs/releases/0.0.37.md)). Diff is tested on Linux and macOS (Apple Silicon), with automated
GUI interaction coverage on Linux. Lenz Code and the launcher are verified on Linux;
native macOS validation is pending. Lenz Code edits existing files in its window on Linux (X11 and Wayland) and macOS, and in the terminal on both. It has desktop and terminal adapters. See the [Diff macOS figures and known costs](docs/performance.md#macos). Windows x64 [compiles and is packaged as a portable zip, but is not yet verified there](docs/windows.md).

## Screenshots

| | Desktop | Terminal |
|---|---|---|
| **Lenz Code** | [![Lenz Code showing a Rust file, project explorer and highlighted search matches](docs/images/code-editor.png)](docs/images/code-editor.png) | [![Terminal Lenz Code with the same project and file](docs/images/code-tui.png)](docs/images/code-tui.png) |
| **Lenz SQL** | [![Lenz SQL with a console, its result as a table and the Database panel](docs/images/sql-editor.png)](docs/images/sql-editor.png) | [![Terminal Lenz SQL with the same console and result](docs/images/sql-tui.png)](docs/images/sql-tui.png) |
| **Markdown preview** | [![Lenz Code rendering Markdown properties, callouts, code and a checklist](docs/images/code-markdown.png)](docs/images/code-markdown.png) | |

| | Diff GUI | Diff terminal |
|---|---|---|
| **Repository** | [![Repository window with branch graph, commit log and the selected Change Set](docs/images/gui-repository.png)](docs/images/gui-repository.png) | [![Terminal repository view with the same log and Change Set](docs/images/tui-repository.png)](docs/images/tui-repository.png) |
| **Merge** | [![Three-way Merge View with Ours, Result and Theirs](docs/images/gui-merge.png)](docs/images/gui-merge.png) | [![Terminal Merge View](docs/images/tui-merge.png)](docs/images/tui-merge.png) |
| **Compare** | [![Markdown Preview comparison](docs/images/gui-markdown.png)](docs/images/gui-markdown.png) | [![Terminal comparison with syntax highlighting and files list](docs/images/tui-comparison.png)](docs/images/tui-comparison.png) |

## Features

### Lenz Code

A bounded SQL completion check (512 tables × 16 columns, Linux release, ten alternating pairs)
measured **1.84→1.86 ms per completion** after the default-schema fix; paired differences varied in both
directions. This is core computation, not popup latency; see the [SQL completion notes](docs/optimization-notebook.md#sql-metadata-completion--2026-10-29).

A Linux release project-edit check completed **4,220 cycles in 120 seconds**, each replacing
4,000 matches across 40 files and checking exact per-file Undo and disk bytes. Core preview/Apply
medians were **2.33/10.45 ms**; see [validation results and frontend measurement limits](docs/research/project-replace-rename-validation.md).

- **Explore code** with a project tree, file finder, tabs, independent split panes,
  breadcrumbs, outline, folding and sticky declarations.
- **Edit archive members** by opening a ZIP or tarball, including nested archives. Open a member,
  edit it normally and Save to update the archive while preserving its other members.
- **Navigate** with bookmarks, recent files and locations, and back/forward history.
  Installed language servers add definitions, usages, documentation, call/type
  hierarchies, semantic colours and inlay hints; availability depends on the provider.
  Dependency definitions reveal a lazy **Libraries** section for browsing their source files.
  F2 offers [project-scoped LSP settings](docs/code/providers.md#project-language-server-settings),
  including a reversible Ruby tooling-gem exclusion toggle and a reset to inherited settings.
- **Run and debug** from [Run Configurations](docs/code/debugging.md), in both the desktop and the terminal editor: any
  command, and the programs and tests of Ruby, Go, Python, Java and Kotlin (Maven, Gradle), JavaScript and TypeScript
  (Node, Bun), Rust, C and C++ (CMake), Blood, Rattle and shell scripts. Each project in the opened folder has its own: a
  Rails server, a Go module's programs, a package's `dev` script or a CMake target is found by itself. All but Rattle and
  shell scripts debug: breakpoints with conditions, log messages and hit counts, stepping, threads, the call stack,
  variables, watches, evaluation, and values on hover and beside the lines. For Ruby the debugger also attaches to a
  server started elsewhere (`bin/dev`).
- **Choose the tools** of each project: [the installed version](docs/code/debugging.md#choosing-the-tools) of its language
  (from mise, asdf, rbenv, nvm, SDKMAN, rustup, conda, Poetry and more), which its programs, tests, debugger and language
  server then use; [what runs its tests](docs/code/testing.md#choosing-the-runner) (pytest, unittest or Django; Vitest, Jest,
  Node or Bun) and what that command starts with (`uv run pytest`); and for Rust, C and C++ on Linux,
  [LLDB or GDB](docs/code/debugging.md#lldb-or-gdb).
- **Replace across a project** with a preview of each affected file, inclusion controls and undoable draft edits.
  **Rename Symbol…** uses the language server and the same preview before applying changes. See the
  [replacement and rename guide](docs/code/README.md#project-replacement-and-symbol-rename) and
  [Linux validation results](docs/research/project-replace-rename-validation.md).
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
  [AI features guide](docs/ai.md) to turn them on and start, and the [reference](docs/tui.md#ai-features), which covers both apps.
- **Share appearance** with Diff: theme selection, custom themes and desktop font
  preferences. Each app keeps its own documents and navigation state.

Lenz Code edits stay in shared drafts until Save or Save As writes the file. Checkouts and branch operations
change repository state explicitly. Both apps browse archives; Code also saves member edits back into them.
See the [Lenz Code guide](docs/code/README.md#editing-archives) for controls and limits,
and [language-server compatibility](docs/code/providers.md) for setup and provider side effects.

The internal snapshot migration measured core text availability at **0.888 → 0.912–0.976 ms**
for the 945,000-byte fixture; the measured performance exception was accepted. This endpoint
excludes frontend painting and does not enable editing. See the [snapshot measurements](docs/research/code-snapshot-migration-performance.md)
for repeated timing, sustained memory, unsuccessful experiments and remaining limits.

The combined rendering/analysis migration added **0.72 ms / 9.87 ms** to syntax
readiness for 56 KB / roughly 1 MiB fixtures and **1.79 MiB** settled stress RSS;
these documented costs were accepted. Cached navigation improved. See the
[completed snapshot batch](docs/research/code-snapshot-batch-08-10.md) for the
phased validation, measurements and remaining limits.

Pending syntax and semantic colours stay on unchanged text while checks run. A Java component probe after 512
edits measured **0.471 ms** for 60 rows of combined mapped colour lookup; this excludes painting and display latency.
Long completion documentation is shaped in cancellable background work. See the
[editor polish findings](docs/optimization-notebook.md#editor-polish--2026-10-28) and
[data editor checks](docs/optimization-notebook.md#data-editor-and-syntax-checks--2026-10-28) for scope and evidence limits.
Inline diagnostics paint outside source text; matched short native error-present editing measured **5.04→5.05 s**
of process CPU over about 3.46 s of input. See the [inline diagnostic measurements](docs/optimization-notebook.md#inline-diagnostics-and-explorer-error-styling--2026-10-28)
for memory, feedback endpoints and unverified platforms.

Explorer copy/history checks include actual Wayland/Nautilus file paste and a checksum-verified 32 MiB folder copy.
Matched GUI typing CPU remained **5.21→5.21 s**; repeated terminal arrow-key feedback was **0.659→0.651 ms** to first
PTY bytes. See the [explorer measurements](docs/optimization-notebook.md#explorer-commands-and-file-clipboard--2026-10-29)
for memory, workload scope and unverified platforms.

### Lenz SQL

- **Connections** to SQLite, DuckDB (through your own `duckdb` CLI), PostgreSQL and Redshift (untested against a live
  cluster), added and edited in a form; passwords stay in the OS keyring or a file only you can read, and TLS
  defaults to verify-full.
- **Read-only by default**, enforced by the database. **Allow Writes** opens one explicit transaction until Commit
  or Rollback, and a **Production** connection asks for its name first.
- **Consoles** are `.sql` files edited by Lenz Code, with a **run gutter** (▶ per statement, then its outcome) and
  completion from the schema; the **Database panel** lists connections, their consoles and their schema.
- **Results** as a table of 500-row pages with sort, filter, rectangle selection and tab-separated copy; twelve kinds of
  chart, pivot tables among them; export to CSV, TSV, JSON or JSON Lines; per-connection query history.
- **Compare two results**: keep one, change the query, run again, and see which rows changed, are new or are gone.
- **Dashboards** of saved charts, read together: point at a date and every chart marks it, click a bar and the others filter
  by it. Charts and dashboards are text files you can keep in git.
- **Your agent**, Claude Code or pi, answers questions about the data with a chart beside its SQL, or makes a dashboard. It
  only reads, and sees no rows of a **Production** connection until you allow it.
- **Schema compare** writes two schemas as normalized DDL and opens Lenz Diff on them.

See the [Lenz SQL guide](docs/sql.md).

### Diff and merge

- **Compare** files, directories, revisions, the index or the working tree, with word/character/line highlighting, whitespace and case modes, three scroll modes, syntax highlighting, sticky scroll (the enclosing declarations stay pinned at the top of each pane) and blame annotations.
- **Apply changes**: move Change Blocks with ≫ / ≪ and revert hunks. Changes stay as a draft until you save. Every applied change stays visible as Applied or Undone, with selective Undo.
- **Browse** the repository: commit log with branch graph, file history (`--follow`), Change Set search and read-only GitHub pull requests with descriptions and review threads.
- **Merge**: a three-way Merge View, a Conflict List for whole merges/rebases/cherry-picks, and a Version Picker for binary files. The Merge View applies every non-conflicting change as soon as it opens and never drops a conflict: an insertion or deletion that could equally sit right before the other side's change (repeated lines) is a conflict, as git makes it. When git finds conflicts in a file the Merge View settles completely, a notice says so.
- **Images**: two-up, swipe, onion skin and difference modes, with zoom and opacity. An SVG opens as its rendering and adds **Source**, its line diff with find and copy, because scripts, links and text (Lenz loads no fonts) draw nothing; an SVG that cannot be drawn shows its text with the reason. A comparison is called identical only when its bytes are.
- **Archives as folders**: a changed `.zip` or tarball (`.tar`, `.tar.gz`/`.tgz`, `.tar.bz2`, `.tar.xz`, `.tar.zst`) is listed as a folder of the files that changed inside it, each with its own comparison. Archives inside archives open too. RAR is shown as a binary file.
- **Folders**: a folder heading in Files collapses and expands with its arrow; archives start collapsed with their file count. A click on a folder's name shows its **Folder Summary**: the folder's changed files with the lines each added and removed.
- **Scrollbars**: each Side, the unified pane, each Merge View pane and the Markdown preview has an IntelliJ-style scrollbar: drag the thumb, click the track to page, and click a coloured mark to go there. Marks show unresolved conflicts, the current Change Block, find matches and the other Change Blocks, the most important winning where they meet; the preview's has no marks. The terminal app draws it as one column; see [terminal differences](docs/tui.md#differences-from-the-gui).
- **Markdown Preview**: an Obsidian-like reading view (callouts, properties, highlights, tags, wiki links, footnotes, local images), Inline with removed words struck in place or Side by side, with change bars beside each changed block; every source change stays reachable. The terminal app shows it too, with images as real pixels in kitty and Ghostty.
- **Themes**: 20 bundled dark/light palettes, including Lenz's own Strata and Slate pairs, Nord, Everforest, Kanagawa, Dracula, One Dark, Rosé Pine, Flexoki and Solarized; system/Omarchy following and custom TOML themes. See the [theme list](docs/themes.md).
- **Safe writes**: atomic, keeping encoding, BOM and file mode, and never over a file that changed on disk since Lenz read it or one you can't write. Saved lines take the file's line ending: a file with mixed endings is saved with the one most of its lines use (Lenz Code keeps each line's ending exactly). A lone carriage return isn't a line break, so a classic Mac OS file shows as one line.

## Install

Builds for macOS (Apple Silicon) and Linux (x86_64, aarch64) are on the [GitHub Releases page](https://github.com/aantoniadis/lenz/releases); the current one is a beta.

- **Homebrew** (macOS arm64, Linux): `brew install aantoniadis/lenz/lenz`, from the tap's formula (`packaging/homebrew/lenz.rb`). On macOS the formula keeps `Lenz.app` (Lenz Code), `Lenz Diff.app` and `Lenz SQL.app` in its own prefix; for Launchpad and Spotlight, link them into `/Applications` (the links follow upgrades; remove them after `brew uninstall`):

  ```sh
  ln -s "$(brew --prefix lenz)"/Lenz*.app /Applications/
  ```
- **Arch Linux**: `packaging/aur/PKGBUILD` builds `lenz-bin` from the release tarball: `curl -LO https://raw.githubusercontent.com/aantoniadis/lenz/main/packaging/aur/PKGBUILD && makepkg -si`. It will be submitted to the AUR as `lenz-bin` once account registration there reopens.
- **Tarball**: `lenz-<version>-<target>.tar.gz` from the [releases](https://github.com/aantoniadis/lenz/releases) holds `lenz`, `lenz-code`, `lenz-code-tui`, `lenz-diff`, `lenz-diff-tui`, `lenz-sql`, `lenz-sql-tui`, this README and the licences; put the seven executables on your `PATH`, together. On macOS they are inside `Lenz.app`, `Lenz Diff.app` and `Lenz SQL.app` (so the Dock shows each app's icon), with a symlink for each executable: keep the symlinks and the three bundles together.
- **Windows x64** (from 0.0.28; not yet verified on a Windows machine): `lenz-<version>-x86_64-pc-windows-msvc.zip` holds the seven `.exe` files, with the C runtime built in (no Visual C++ Redistributable needed); unpack it and put the folder on your `PATH`. For JetBrains Mono and the terminal icons, install a [Nerd Font](#terminal-icons-nerd-fonts). See [Windows](docs/windows.md).
- **From source**: build the release package with `packaging/package.sh <version>` and put the seven executables from `target/package/lenz-<version>-<target>/` on your `PATH`; see [Build](#build) for the system libraries.

Every package installs all seven executables; `lenz` finds the others beside it. Linux binaries need glibc 2.35 or later; the GUI also loads the system's libxkbcommon-x11, libxcb and Vulkan loader at runtime (Debian/Ubuntu: `libxkbcommon-x11-0 libxcb1 libvulkan1`), which desktop installations already have.

Lenz runs the first `git` on its `PATH`, then one installed where an app started from the desktop cannot look: on macOS Homebrew's and MacPorts' prefixes and the Command Line Tools' own `git`, on Linux `/usr/local/bin` and Homebrew's `/home/linuxbrew/.linuxbrew/bin`. macOS's `/usr/bin/git` is Apple's stub and is only run when the Command Line Tools are installed, so an installed Homebrew git is used instead of asking for them; `LENZ_GIT` names an absolute path to run instead.

Linux tarballs include three desktop entries, each with its own icon, **Lenz Code** (`lenz.desktop`), **Lenz Diff** (`lenz-diff.desktop`, which opens the comparison/repository chooser described below) and **Lenz SQL** (`lenz-sql.desktop`); the AUR and Linux Homebrew packages install them.

## Build

Needs a stable Rust toolchain and git 2.30 or later at runtime. Before git 2.35, `merge.conflictStyle=zdiff3` is refused by git itself, in its merges as in the Merge View and Re-open, which then show git's error.

### Command family

With the system libraries listed below, build every app and stage the seven commands together:

```sh
scripts/try-launcher.sh
target/launcher-trial/lenz path/to/project
target/launcher-trial/lenz path/to/source.rs
target/launcher-trial/lenz --tui path/to/source.rs
target/launcher-trial/lenz diff --no-index left.txt right.txt
target/launcher-trial/lenz diff --tui --no-index left.txt right.txt
```

The script prints the staging directory (which may differ with a custom Cargo target directory).
It installs nothing globally. Cargo's build names differ from the installed ones: `lenz-launcher` is `lenz`,
`lenz-code`, `lenz-code-tui`, `lenz-sql` and `lenz-sql-tui` keep their build names, and Diff's `lenz` and `lenz-tui` become
`lenz-diff` and `lenz-diff-tui`. To build only Lenz Code, use `cargo build --release --locked -p code-gui`
and run `target/release/lenz-code`. Lenz Code opens Lenz Diff (Show Diff, test value mismatches) from beside itself
and, in a Cargo target folder, finds it by its build name, so also build `-p lenz` (and `-p lenz-tui` for the
terminal editor) there.

### Diff binaries

```sh
cargo build --release --locked -p lenz       # GUI: target/release/lenz
cargo build --release --locked -p lenz-tui   # TUI: target/release/lenz-tui
```

On Linux, gpui needs: `libxkbcommon-x11-dev libwayland-dev libfontconfig-dev libx11-xcb-dev libvulkan1 libglib2.0-dev libzstd-dev` (Debian/Ubuntu names). On macOS, full Xcode with the Metal toolchain (`xcodebuild -downloadComponent MetalToolchain`).

On Windows x64, Rust's MSVC toolchain needs Visual Studio's C++ build tools and the Windows SDK (Visual Studio 2022 or its Build Tools, workload **Desktop development with C++**), and `packaging/package.sh` runs in Git Bash with Python 3:

```powershell
winget install --id Microsoft.VisualStudio.2022.BuildTools --override "--passive --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
winget install --id Rustlang.Rustup
winget install --id Git.Git
winget install --id Python.Python.3.13
```

See [Windows](docs/windows.md) for the package build, the Linux cross-check, and what is missing.

### macOS app bundle

`cargo build` makes bare executables. They work, but the Dock shows a generic icon while they start and quit, and Lenz Diff's own only once its window is up. For the right icon throughout, build the release package, which puts the seven executables in three bundles: `Lenz Diff.app` and `Lenz SQL.app` hold those two apps, `Lenz.app` holds Lenz Code, the launcher and the terminal apps:

```sh
packaging/package.sh 0.0.37
```

The bundles are in `target/package/lenz-0.0.37-aarch64-apple-darwin/`, next to a symlink for each executable; the same folder is packed as `target/package/lenz-0.0.37-aarch64-apple-darwin.tar.gz`. `cargo build` does not update them: run the script again after changes. The argument is the bundles' version (Finder's Get Info) and goes into the file names; About shows the workspace version. It builds in `/tmp/lenz-dist` (set `CARGO_TARGET_DIR` to choose another folder outside your home): the shaders record their build folder, and no home folder may ship. The script creates that folder private (0700) and stops before building if it is a link, another account's, or writable by group or others.

```sh
open target/package/lenz-0.0.37-aarch64-apple-darwin/Lenz.app                          # Lenz Code, as from Finder
target/package/lenz-0.0.37-aarch64-apple-darwin/lenz diff path/to/left path/to/right  # a comparison
```

To install them, copy all three bundles to `/Applications` (they find each other there, so keep them in one folder) and put symlinks to the executables in their `Contents/MacOS/` folders on your `PATH` (as the Homebrew formula does); launched through them, from a terminal or as a git difftool, each app still shows its icon.

## Usage

This is Diff's reference; Lenz Code usage is in the [Lenz Code guide](docs/code/README.md).
`lenz diff --tui` (the terminal) takes the same arguments as `lenz diff`, and `lenz-diff` and
`lenz-diff-tui` take them without the prefix. The git grammar mirrors `git diff`:

| Command | Shows |
|---|---|
| `lenz diff` | working tree vs index (unstaged changes), plus untracked files |
| `lenz diff --staged` (or `--cached`) | index vs HEAD |
| `lenz diff <rev>` | working tree vs `<rev>`, plus untracked files |
| `lenz diff show <commit>` | that commit vs its first parent; root commits compare with the empty tree, merge commits use their first parent |
| `lenz diff --new-comparison` | choose two files, two folders, or a repository |
| `lenz diff A B`, `lenz diff A..B` | revision `A` vs revision `B` |
| `lenz diff A...B` | merge base of `A` and `B` vs `B` |
| `lenz diff ... -- <path>...` | only these paths (relative to the current directory) |
| `lenz diff <left> <right>` | two files, or two directories paired by relative path (inside a repository, the files git lists, submodules and nested repositories included; files their `.gitignore` files or your own global excludes ignore are skipped, but never by a compared folder's `.git/info/exclude` or repository-local `core.excludesFile`, and a `.gitignore` that ignores itself is still compared; `.git` never compared) |
| `lenz diff --no-index <left> <right>` | the same, even if an argument names a revision |

Browsing the repository:

| Command | Opens |
|---|---|
| `lenz diff log [<rev>...] [-- <path>...]` | the Repository Window: sources sidebar, commit log with branch graph, the picked Change Set below |
| `lenz diff log --follow <file>` | one file's history |
| `lenz diff branch [<branch>] [--base <branch>]` | a branch's changes since it split from its base (the current branch with its working tree); a branch named `branch` is typed `heads/branch` |
| `lenz diff pr [<number>\|<url>]` | a GitHub pull request, read-only (needs `gh`, run inside a clone) |
| `lenz diff` in a repository without changes | the Repository Window on HEAD |

In the Repository Window, a branch's right-click menu checks it out (a remote branch as a local branch tracking it) and makes **New Branch from Here…**; **Show Branch Changes** shows what the branch changed since it split from its base (for the current branch, the working tree and untracked files too); **Compare with Branch…** picks another branch and compares the two tips; **Compare with Current** compares its tip with the current branch's. The base is `main`, `master` or the remote's default branch; **Change Base…** in the palette picks another and remembers it for that branch (shared with Lenz Code, kept in `$XDG_STATE_HOME/lenz/branch-bases.json`), and a remembered base that no longer exists is forgotten with a notice. Ctrl+T (Cmd+T on macOS) switches the shown pair between since-base and tips; the title reads `topic since main` or `topic ↔ main`, and the log lists the pair's commits. A tag's menu checks it out on a detached HEAD; another worktree's **Compare with Working Tree** compares the two folders. The command palette adds **New Branch…**, **Checkout Tag or Revision…** and **Show Branch Changes**, which always shows the branch you are on, whatever row is selected. Local changes go along when git allows; otherwise **Smart Checkout** stashes and restores them and **Force Checkout** discards them after a second confirmation; untracked files in the way must be moved first. Unsaved edits in Lenz Diff must be saved or discarded before a checkout. Checkouts run git as your terminal would, hooks and filters included; nothing else does. Every other git command Lenz runs reads its log and ref output as UTF-8 whatever the repository's `i18n.logOutputEncoding` or `i18n.commitEncoding` says, and every one, Mark resolved, Re-open and the pull-request fetch included, runs no hooks and none of the programs the repository's own config names (filter, textconv and merge drivers, an fsmonitor hook, a signature verifier), also not in repositories nested inside it; Re-open writes git's own conflict markers. It never fetches the missing objects of a partial clone: a comparison, rename check or blame that needs an object not fetched yet fails with git's message until you fetch it yourself (this needs git 2.45 or later; older git refuses such a repository). A pull-request fetch is refused while the repository's own config sets proxy, TLS, cookie, credential, URL-rewrite, protocol or ssh settings, and a repository whose config names a driver or hook with `=` in its name, which Lenz cannot switch off, is refused outright.

Resolving conflicts:

| Command | Opens |
|---|---|
| `lenz diff merge [<path>...]` | the Repository Window on the **Conflict List** of the merge, rebase, cherry-pick, revert or stash pop in progress (plain `lenz diff` does too while one is) |
| `lenz diff merge <base> <local> <remote> <merged>` | one file in the **Merge View** (what `git mergetool` runs); works outside git too |

Diffs given on the command line (and `git difftool`) open with the branches and history hidden (Files shows when there is more than one file); Esc shows the picker. **Focus** (**Overview | Focus** in the top bar, `f`, Enter in the log, or a double click on a commit) hides Branches and History, leaving Files and the diff; Focus again or Esc restores them. Two arguments are compared as plain files when both exist on disk and neither names a commit. In directory mode, byte-identical files at different paths are shown as renames.

Options:

- `--no-untracked`: hide untracked files.
- `--name <label>`: label for a single Comparison (may be empty).
- `-w`, `--ignore-all-space`; `--whitespace=default|trim|ignore|ignore-chunks`: starting Whitespace Mode.
- `-i`, `--ignore-case`: start with Ignore Case on.
- `--highlight=word|char|line`: starting Highlight Level; `--scroll=shared|aligned|padded|independent`: starting Scroll Mode (Aligned keeps matching lines level while each side scrolls its own lines; Independent never moves the other side).
- `--blame`: start with Blame Annotations on; `--line <n>`: open the first file at line `n` of the right Side.
- `--about`: show version, platform and licence information without opening a comparison.

**Outside a repository**, plain `lenz diff` offers **Compare Files**, **Compare Folders** and **Open Repository** (F1/F2/F3 or a click). The same chooser opens anywhere with `lenz diff --new-comparison`, or **☰ → New Comparison…** / Commands in an existing comparison. A new comparison opens in a separate window, or an independent terminal view; the current documents and drafts stay open. Enter compares the two paths; Tab switches fields and Ctrl+Space completes a path. The repository path uses Tab completion and can also select a recent repository. All path fields support Ctrl/Cmd+A, caret/word movement and deletion; the GUI supports clipboard paste and the terminal supports bracketed paste. GUI **Browse…** (Ctrl+O) selects the active path.

Repository workflows (`lenz diff log`, `lenz diff show <commit>`, `lenz diff merge`, `lenz diff pr`) started outside Git ask for a repository and retain the requested command. Choosing one reruns it there; Esc cancels with exit code `0`. Two files or folders still compare anywhere. `show` accepts a commit ID or revision, optional comparison options and `-- <path>…`; it shows committed bytes without including local edits or restoring a previous comparison.

Lenz stays in the foreground until its window closes. Exit codes: `0` on a normal close, or when an ordinary Git comparison has nothing to show (it prints `no differences` and opens no window); identical file/folder comparisons and `show` of an empty commit retain a window with an empty result; `2` on bad arguments or startup errors (git missing or older than 2.30, `lenz diff --tui` outside a repository without an interactive terminal). `lenz diff merge <base> <local> <remote> <merged>` exits `0` only after **Done**, `1` when cancelled or closed, so `git mergetool` restores its backup.

### Settings and last position

An optional `~/.config/lenz/settings.toml` (or `$XDG_CONFIG_HOME/lenz/settings.toml`) sets defaults for both frontends. Lenz reads it at startup; **☰ → Settings…** opens it in your editor, first creating it with every option commented out when there is none. A bad value falls back to its default with a notice. Command-line flags and environment variables (`LENZ_EDITOR`, `VISUAL`/`EDITOR`, `LENZ_ICONS`, `LENZ_LOG_DIR`) win over it.

```toml
[gui]
font_family = "JetBrains Mono"   # default: first installed of a built-in monospace list
font_size = 13                   # 8–32
ui_font_size = 13                # menus, lists and bars, 8–32; default: font_size

[view]                           # starting options of each new comparison
whitespace = "default"           # default | trim | ignore | ignore-chunks
ignore_case = false
highlight = "word"               # word | char | line
scroll = "shared"                # shared | aligned | padded | independent
blame = false
markdown = "source"              # source | preview
markdown_layout = "inline"       # inline | side-by-side (Preview)

[tools]
editor = "nvim --clean"
icons = "plain"                  # nerd (default) | plain (TUI)
crash_dir = "~/lenz-crashes"

[session]
restore_place = true
```

Plain `lenz diff` and `lenz diff log` in a repository reopen where you left off: the selected commit, the file and the line. Anything that no longer exists falls back to the normal start, and a merge or rebase in progress always opens its Conflict List. Explicit comparisons, `lenz diff pr`, `lenz diff merge`, difftool and mergetool always open what they name. Positions are kept privately in `~/.local/state/lenz/places/`; set `restore_place = false` to turn this off.

### In the window

- `?` lists every key binding. The command palette (Ctrl/Cmd+Shift+P, F10, double Shift, `:` in the diff, or the **Search or run a command** field in the top bar) lists every action; type to filter, and an unavailable one shows why. In the terminal, double Shift needs a terminal that reports bare Shift presses or releases (the enhanced keyboard protocol, as in Lenz Code).
- The top bar holds the app menu (**☰**), Back and Forward, the repository and its branch, the command field, **Overview | Focus** and the diff options (**View**). The heading over the diff names the file and walks its changes, and switches Markdown and image modes. Branches, History and Files toggle from the status bar. Right-click shows only actions for what is under the pointer.
- Tab/Shift-Tab move focus between panes. Typing in the Files or Commits list searches it; Ctrl/Cmd+F searches the focused text side, Ctrl/Cmd+Shift+F the whole Change Set.
- **Back / Forward** (the arrows in the top bar, Alt+Left/Right, mouse back/forward buttons) return to the previous commit, branch, filter or file history and reopen its file and line; `[` / `]` move between files.
- In **Focus**, commit details sit below the file tree and diff in a full-width panel. **Commit** in the status bar, or **Show / hide commit message** in Commands, hides and restores it. Files can be hidden independently.
- Drag pane dividers to resize; **Reset pane sizes** restores the layout. Narrow GUI Overviews shrink navigation panes to reserve reading space, keeping the preferred sizes for a wider window. Merge finish controls remain available in narrow windows, and recovery warnings wrap.
- `o` opens the file in your editor at the line (`$VISUAL`/`$EDITOR`, or `LENZ_EDITOR` when those are wrappers), `shift-o` in the default app.
- Long histories load in steps of about 50,000 commits beyond what you can see; scrolling, End, searches and filters load more.
- In a pull request, **PR details** (`d`) shows the description, discussion, review summaries and inline review threads.

The terminal frontend has the same top bar, headings, status bar, menus and palette, with terminal-specific keys (`:` or F10 commands, Alt+0 Focus, F8 switches independent views, F6 moves between panes, Ctrl-Q quits). Clipboard uses OSC 52 and images render as terminal cells. See [terminal controls and capability limits](docs/tui.md).

### Terminal icons (Nerd Fonts)

Both terminal apps (`lenz --tui` and `lenz diff --tui`) show file-type icons by default. They are [Nerd Font](https://www.nerdfonts.com/) glyphs, so the terminal needs a Nerd Font, ideally a **Mono** variant so each icon takes one cell. Without one you see boxes or question marks. Lenz never installs fonts. Any Nerd Font Mono works; JetBrainsMono is used below.

1. Install the font:

   ```sh
   # macOS (Homebrew)
   brew install --cask font-jetbrains-mono-nerd-font

   # Arch Linux
   sudo pacman -S ttf-jetbrains-mono-nerd

   # Other Linux: from the Nerd Fonts release
   mkdir -p ~/.local/share/fonts/JetBrainsMonoNerd
   curl -fLo /tmp/JetBrainsMono.tar.xz https://github.com/ryanoasis/nerd-fonts/releases/latest/download/JetBrainsMono.tar.xz
   tar -xJf /tmp/JetBrainsMono.tar.xz -C ~/.local/share/fonts/JetBrainsMonoNerd
   fc-cache -f
   ```

   On Windows, download `JetBrainsMono.zip` from the [Nerd Fonts releases](https://github.com/ryanoasis/nerd-fonts/releases/latest), extract it, select the `.ttf` files, and choose **Install** (or **Install for all users**) from the right-click menu. Windows ships no JetBrains Mono, so this also gives the desktop apps their code font; without it they use Cascadia Mono or Consolas.

2. Select **JetBrainsMono Nerd Font Mono** as your terminal's font, then restart the terminal:

   | Terminal | Setting |
   | --- | --- |
   | Ghostty | `font-family = "JetBrainsMono Nerd Font Mono"` in `~/.config/ghostty/config` |
   | Kitty | `font_family JetBrainsMono Nerd Font Mono` in `~/.config/kitty/kitty.conf` |
   | Alacritty | `[font.normal]` then `family = "JetBrainsMono Nerd Font Mono"` in `~/.config/alacritty/alacritty.toml` |
   | WezTerm | `config.font = wezterm.font("JetBrainsMono Nerd Font Mono")` in `~/.wezterm.lua` |
   | foot | `font=JetBrainsMono Nerd Font Mono:size=11` in `~/.config/foot/foot.ini` |
   | iTerm2 | Settings → Profiles → Text → Font |
   | Terminal.app | Settings → Profiles → Text → Font → Change… |
   | Windows Terminal | Settings → Profiles → Defaults → Appearance → Font face |

3. Check: `fc-list | grep -i "JetBrainsMono Nerd Font Mono"` on Linux lists it, and file names in `lenz --tui` show their icons.

To turn icons off:
- **Lenz Code:** **File Icons** in the View menu (remembered).
- **Lenz Diff:** the ☰ toggle, or `icons = "plain"` under `[tools]` in the [settings file](#settings-and-last-position).
- **Either, for one run:** `LENZ_ICONS=plain`.

### Editing and saving

In editable text comparisons **Undo** (Ctrl/Cmd+Z), **Redo** (Ctrl/Cmd+Shift+Z) and **Save** keep their shortcuts and are in the command palette with **Discard unsaved changes**; the toolbar shows them only in the Merge View. Hunk moves stay pending until **Ctrl/Cmd+S** (Ctrl-S in the TUI comparison pane). **Revert hunk** restores the left version on the right working-tree side. Drafts survive file switches and repository refresh, and Lenz asks before closing or changing comparisons with unsaved drafts: quitting again right away closes without saving them, and any other key keeps the window.

**Discard file** is a separate confirmed Git action: it restores the index version, preserves staged changes, restores tracked deletions, and offers **Undo Git discard**.

A click on a folder heading's ▾/▸ arrow collapses or expands it, and a click on its name shows the Folder Summary in place of the comparison. In Files, the arrow keys walk files and headings like a tree: on a heading Left collapses and Right expands it, and Left on a file moves to its folder's heading. In the summary, Enter opens the selected file, Left/Right collapse or expand the folder, and Esc returns to the file behind it. `]`/`[` and n/p skip files in collapsed folders. The command palette has **Show folder summary**, **Collapse folder**, **Expand folder**, **Expand all folders** and **Collapse all archives**. An archive starts collapsed; once you expand one it stays expanded while you browse other commits. Line counts are computed in the background, a few files at a time, as `git diff --numstat` counts them; binary files show their sizes and files over 20 MiB say "large file".

Files inside an archive are read-only: Apply, Revert hunk and Discard are refused with the reason, and **Show file history** follows the archive itself. Lenz reads archives in memory and never extracts them to disk. Members are compared by size and a SHA-256 of their content, so every tar member and every Zstd frame is read. Between two zips of at most 64 MiB each, a file whose compression method, flags, sizes, CRC-32 and stored (compressed) bytes are all the same on both sides is unchanged without being decompressed; every other zip member is decompressed (which also checks its CRC-32) and hashed, so an unchanged member with a damaged CRC-32 goes unnoticed. An archive over 512 MiB, or one that cannot be read, stays one binary file with a note saying why. So does one whose files are all unchanged and only its packing differs, and one whose files Lenz cannot list as GNU tar, bsdtar or UnZip would extract them: headers that name a file two ways, a path listed twice, a file named outside the archive, a tar entry type Lenz does not read, a PAX sparse file, data stored on a directory, link, device or FIFO entry (extractors read it as further members), a PAX size that is not a plain number, a name holding a NUL, an encrypted zip member or one compressed in a way Lenz does not read, or a changed zip member that cannot be read.

### Merging

In the **Merge View** the Result starts from the Base with every non-conflicting change applied. Resolve each red **Conflict** with the arrows beside it: → (Ours), ← (Theirs) — both, in the order clicked — or ✕ (keep the Base), or the keys `alt-shift-→ ← ↓ backspace`. **Resolve simple conflicts** (in the command palette) resolves Conflicts whose edits don't overlap word by word. `ctrl-s` saves; Conflicts left are written as git conflict markers in your `merge.conflictStyle`, with both versions kept, so saving early never loses a change. `ctrl-enter` is **Done**. Binary files open in the **Version Picker**: take one version whole. **Reopen conflict** resets an individual resolution.

git runs the merge tool once per file; `lenz diff merge` instead opens one window on every conflict (text, binary, deleted, symlink, submodule) with **Mark resolved** for each file.

### What Lenz writes

Only the files you act on: a Merge View's Result when you save, a whole version taken in the Version Picker, a text draft when you save it. Lenz stages only when you press **Mark resolved** (`git add`, or `git rm` for a deletion; **Re-open** restores the conflict markers), and never commits, checks out, continues or aborts a merge or rebase. Besides that: a pull request's objects under `refs/lenz/pr/*` (removed on exit) and, if you choose Speed up history, git's commit-graph file.

### Crash reports

A panic saves a local diagnostic report. **Report last error** in either command menu, or `lenz diff report --last` / `lenz diff --tui report --last`, opens an editable GitHub issue draft; `--print` shows the report location and link instead. The draft holds metadata only and uploads nothing. See [crash reporting](docs/crash-reporting.md).

## git difftool

```sh
git config --global diff.tool lenz
git config --global difftool.lenz.cmd 'lenz diff --name "$MERGED" "$LOCAL" "$REMOTE"'
git config --global difftool.prompt false
```

Prefer `git difftool -d` (for example `git difftool -d main...HEAD`): it opens one window for the whole Change Set instead of one window per file. Use `lenz diff --tui` in place of `lenz diff` for the terminal frontend. Configurations from 0.0.1 that run plain `lenz` open Lenz Code instead; add `diff`, or run `lenz-diff` directly.

## git mergetool

```sh
git config --global merge.tool lenz
git config --global mergetool.lenz.cmd 'lenz diff merge "$BASE" "$LOCAL" "$REMOTE" "$MERGED"'
git config --global mergetool.lenz.trustExitCode true
git config --global mergetool.prompt false
git config --global mergetool.keepBackup false   # optional: Lenz writes atomically, so the .orig files are just clutter
```

## Performance

The [Code branch-picker audit](docs/research/code-branch-picker-audit.md) measures
usable cached choices at **20.635 → 1.407 ms** on 1,000 generated branches and
three worktrees. Its first PTY frame takes **0.727 → 1.354 ms**, now containing
choices instead of a loading placeholder. Six editor pairs retain a small TUI
key-feedback tendency of about **0.04 ms**; the user accepted this measured
tradeoff on 2026-11-10.
The report includes the passing full gate/native replays, normal release builds,
repeated samples, a reverted cache-layout experiment and native-platform limits.

The [0.0.14 validation](docs/research/release-0.0.14-validation.md) passes the fresh
combined-tree gate and full suite: **133 cases, 394 metrics, no skipped workloads**.
Three alternating normal-release pairs measured large-comparison view construction
at **3.96 → 2.16 ms** after reducing allocations. Five startup and six frontend
interaction pairs found overlapping Find-scroll and resize ranges; those endpoints
remain inconclusive. The baseline already includes PRs 49–52, rather than pristine
0.0.13. The report records actual stress duration, memory, retained failures and
native-platform limits.

Archive editing checks on Linux listed a 5,000-file ZIP in **3.32 ms** and gzip/Zstd TARs in
**17.10 / 16.55 ms**; replacing two small members alongside 8 MiB of untouched payload took
**22.35 / 125.21 / 140.50 ms**. These are completed codec operations, excluding disk writes and
frontend painting. A 21-second rewrite/cache stress checked 170 cycles. Ordinary startup and input
repeats found no consistent latency regression; terminal search used about 0.6 MiB more RSS, mostly
file-backed pages. See the [archive and recovery checks](docs/optimization-notebook.md#archive-editing-and-recovery-checks-2026-11-09)
for fixtures, memory, repeat results and limits.

The [integrated-editor Linux validation](docs/research/code-integrated-editor-linux-validation.md)
records a fresh complete CI pass, 62 available-provider checks, native SQL/X11/PTY safety and the
completed Linux measurement campaign. Final 180-second Lenz Code PTY settled RSS was **45.70→40.00 MiB**;
ordinary GUI editing repeats measured **162.69→207.71 MiB** settled RSS. Cached operations and
other memory/throughput costs are detailed in the report. **The single cost decision remains pending**;
this is not complete native release acceptance. Editing on macOS (window and terminal) is enabled from 0.0.8.

The [earlier Linux validation on 2026-10-21](docs/release-validation.md) passed the
full suite: **133 cases, 394 metrics**, plus ten live language-server lifecycle
checks. Fresh paired runs measured Lenz Code wheel feedback at **26.00→26.01 ms**
and Rails recovery after lost watcher events at **6.79→0.95 seconds**. The report
records startup, memory, stress, collector corrections and remaining native macOS
checks. The measurements below retain their original fixtures and endpoints.

### Lenz SQL

On Linux (private display, 200,000-row table), the terminal app shows a SQLite statement's first page **2.1–2.5 ms**
after F9 (DuckDB through its CLI 7.9–8.8 ms, a local PostgreSQL 12.2–17.1 ms), holds all 200,000 fetched rows in **89
MiB** RSS, and stops a running query in **0.9 ms** median (DuckDB 8.7, PostgreSQL 2.4) over about 700 Run/Stop cycles
per kind, RSS growing less than 0.5 MiB. Idle with a connected console it uses no CPU in the terminal and 2–3 ticks per
10 s in the GUI (246 MiB). Lenz Code and Lenz Diff measured against `main` show no difference beyond the run-to-run
spread, except Diff's GUI RSS 1.4 MiB higher after launch, all of it the executable's own resident pages. Stripped
`lenz-sql` is 10% and `lenz-sql-tui` 15% larger than Lenz Code's. See the [release validation
measurements](docs/optimization-notebook.md#lenz-sql-release-validation--2026-12-07); Redshift, macOS and Windows are
unmeasured.

A dashboard of 20 charts with 10,000 rows each follows the pointer in **4.4–4.8 ms** a frame in the window and **2.0–2.1 ms** in the
terminal, and scrolls in 4.7–4.9 and 3.3–3.6 ms (medians, without the graphics card's part). It adds about 52 MiB while
it is open. One chart of 50,000 points repaints in 0.9 ms, a line of as many in 11 ms. See the [chart and dashboard
measurements](docs/optimization-notebook.md#lenz-sql-charts-and-dashboards--2026-12-29).

### Lenz Code

The AI features, built in by default and off until turned on in the application menu, add **1.3 MB** to the desktop program and
**1.2 MB** to the terminal one. In alternating Linux release runs against a build without them, start, memory with ten tabs,
editing and idle wake-ups stay within the spread between runs, with the setting off or on. With a Walkthrough of twelve steps open
a desktop frame takes **0.40 ms** against 0.20 ms, a terminal frame **0.24 ms** against 0.20 ms, and a key typed in 10,000 lines about
**0.4 ms** more. A canvas adds **0.03 ms** to a desktop frame and a map of 40 stops **0.3 ms**. An agent's own memory is its own, as in any
terminal. See the
[notebook](docs/optimization-notebook.md#what-the-ai-features-cost--2026-12-20).

Running and debugging takes nothing until you first choose Run or Debug. Each language was measured against the build before
it: opening a project, typing, saving and memory with ten tabs stay within the spread between runs, except 5–10 MiB more in a
40,000-file Go folder with test files open. The newest languages (C, C++, Kotlin, Blood, Rattle and shell scripts) add
**3.2 MB** to the desktop program and **4.1 MB** to the terminal one. See the
[notebook](docs/optimization-notebook.md#running-and-debugging-in-eleven-languages--2026-12-27).

Running Ruby tests leaves ordinary files unchanged. A test file's background parse takes **2–10%** longer, after its text
is shown: **25.5→27.9 ms** at 56 KB and **495.7→520.3 ms** at 1 MiB. Drawing it with a run control on every test costs
about **34 µs** more per desktop frame (**274→308 µs**). These figures come from alternating Linux release pairs. Both
costs are **pending agreement**; see the
[notebook entry](docs/optimization-notebook.md#running-ruby-tests-parse-walk-and-run-controls--2026-12-02).

Against 0.0.6 in alternating Linux release pairs, 0.0.7 opens a 2,000-line file in
**~164 ms p95 versus ~145 ms**, holds **~186 versus ~181 MiB** for ten tabs, and the TUI
holds **~50 versus ~36 MiB** on 100,000 lines with faster input feedback (0.63 versus 0.77 ms).
Project search over 9,000 matches completes in **~17 versus 6.5 ms** (TUI). The
[0.0.7 performance report](docs/code/release-0.0.7-performance.md) has both pairs and attribution.

Linux release build on a private Xvfb display with Mesa software rendering;
generated Rust files, language servers disabled. Startup measures the first content-frame
marker, before GPU presentation and without waiting for syntax highlighting.

| Measurement | Result |
|---|---:|
| Open a 2,000-line Rust file, warm Lenz Code cache (20 launches) | 153 ms median · 156 ms p95 |
| Same file, fresh Lenz Code cache (20 launches) | 152 ms median · 156 ms p95 |
| Ten kept tabs, 20,000 source lines total | 164 MiB settled RSS · 164 MiB peak RSS |

The warm OS page cache and shader cache were retained in both startup cases;
"fresh" means an empty Lenz Code cache. Memory covers Lenz Code process, not language
servers or GPU allocations. See [Lenz Code measurements](docs/code/performance.md) for
raw samples, fixture details, reproduction and limits.

The bounded-source GUI migration measured **142.45→142.39 ms** startup in eight
alternating release pairs, **172.50→172.03 MiB** settled RSS for ten kept tabs, and
matching 15-second wrapped/unwrapped repaint intervals. These use a separate generated
fixture and owned software display; see the [migration measurements](docs/research/code-snapshot-gui.md)
for endpoints and limits, and the [completed batch checks](docs/research/code-snapshot-batch-08-10.md).

The 11–18 editor batch measured core first-text increases of **35 µs / 405 µs** for 50 KB / 945 KB,
TUI first content **7.90→12.07 ms**, and about **20% fewer mixed-stress iterations**. TUI post-workflow
RSS reached **46.42 MiB versus 37.73 MiB**, with a lower candidate band also observed. These new costs
were explicitly accepted on 2026-10-24. GUI startup/cadence remain similar in these software-display samples;
actual scrolling is now checked with changing source crops. See the
[batch performance report](docs/research/code-editor-batch-11-18-performance.md) for all distributions,
RSS/ownership limits, the retained baseline failure and new Save/history measurements.

The 14–23 foundation candidate passes the phased local gate and native Linux input/close checks.
Its paired runs preserve startup/navigation and core-stress throughput, while sustained editing completes
**5.8% fewer cycles**, with **0.048–0.319 ms** higher matched-history edit medians and **0.676 MiB**
more TUI startup RSS. These costs were explicitly accepted on 2026-10-24 and activation merged; see the
[foundation batch report](docs/research/code-editor-foundation-batch-14-23.md) for memory phases,
retained-history proof, source identities and unverified targets.

The integrated terminal editor opened 100,000 plain-text lines in 6.76 ms median
(seven launches), with 0.50 ms median page feedback and 35.9 MiB RSS after a
60-second navigation run. Timings end at PTY bytes, and RSS excludes GPU and
language-server memory. See [Lenz Code TUI verification](docs/code/tui-performance.md)
for the standalone comparison, raw evidence and unverified workloads.

With the terminal panel unopened, matched Linux releases measured warm GUI window mapping
**96.87→96.05 ms** (1,000-line file) and TUI first content **5.79→5.54 ms** (10,000 lines).
Settled RSS medians were **248.75→250.80 MiB** for 100,000-line GUI editing and
**19.77→20.02 MiB** for the 10,000-line TUI, with overlapping run ranges. These short samples
do not establish a speedup or exclude smaller costs. Separate terminal-output checks passed
15 seconds in each adapter and 60 seconds in the core; see the
[terminal validation notes](docs/optimization-notebook.md#integrated-terminal-tabs--2026-10-29)
for workload boundaries, retained attempts and unverified platforms.

Follow-up release checks cover terminal tab names, Find, selected empty lines and search caret input.
Warm GUI mapping was **97.00→96.13 ms** and TUI first content **5.32→5.61 ms**; these are
observations, not speedup claims. Precise GUI edit-latency preservation remains unverified after
controlled repeats; see the [interaction validation](docs/optimization-notebook.md#terminal-interaction-refinements--2026-10-29).

Lazy library browsing revealed a 1,000-file library in 0.811 ms in the shared core, leaving an unopened
10,000-file subtree unread. Paired GUI RSS was 168.78→168.88 MiB; this is a Linux software-rendered sample,
not a native macOS guarantee. See [library browsing validation](docs/code/performance.md#dependency-libraries-in-the-explorer--2026-10-21)
for startup, interaction, cancellation, memory and test limits.

Journey-input checks retained 20-second long-search runs: GUI feedback was 22.82→23.36 ms and terminal
feedback 0.268→0.319 ms. Code TUI retained about 0.6–0.8 MiB more file-backed RSS, with anonymous RSS
unchanged; GUI memory ranges overlapped on repeat. These are feedback and residency measurements,
not completed-frame times or leak proof. See the [journey validation notes](docs/optimization-notebook.md#journey-input-and-comparison-entry-2026-11-08).

The Markdown reading views embed their fonts (2.1 MB in each GUI app) and register a family only when a preview first
needs it: launch time (127.9 → 127.8 ms) and ten-tab memory (179.9 → 180.1 MiB) are unchanged. The first preview a
process opens takes 22–31 ms longer from the key press (85–87 → 109–118 ms on this 62 KB README); later layouts are as
fast as before (about 43 ms), and memory with a preview open is about 3.5 MiB lower. See the
[reading-view measurements](docs/optimization-notebook.md#reading-views-embedded-fonts-and-the-page-layout--2026-11-29).

### Diff and merge

Linux desktop, release builds, medians of three warm launches; the GUI on a software-rendered private X display, the TUI in a 120×36 pseudo-terminal:

| Operation | GUI | TUI |
|---|---:|---:|
| Open a small text comparison | 105 ms · 186 MiB | 8 ms · 10 MiB |
| Open a generated 100k-line comparison | 161 ms · 240 MiB | 28 ms · 55 MiB |
| Open two 4096×4096 PNGs | 187 ms · 706 MiB | 51 ms · 139 MiB |
| Open a 100k-line three-way merge | 249 ms · 307 MiB | 153 ms · 115 MiB |
| Open the repository log (500 commits) | 115 ms · 187 MiB | 7 ms · 10 MiB |
| Page Down in a 100k-line diff | 15.6 ms | 0.6 ms |
| Move through the repository log | 8.6 ms | 0.3 ms |

Opening times run to the GUI's first paint and the TUI's first comparison text; memory is RSS three seconds later (on macOS, the physical footprint). Interaction times are first feedback after the key, not a completed frame on a physical display. Syntax highlighting finishes after first content (0.5–0.9 s on 100k-line inputs in the TUI); a file whose parse and highlighting would take longer than 10 s is shown as plain text instead, with a note in the status line (in Lenz Code, under Problems). On an Apple M2 Mac, GUI first paint is 231–401 ms; see the [macOS results](docs/performance.md#macos).

Folder comparison now streams file contents for equality and rename detection, retaining at most 1 MiB of tiny-file bodies. In a paired Linux release probe with 128 MiB of renamed files, core listing time fell from 232 to 75 ms and peak process RSS from 138.5 to 7.0 MiB. A 31-pair small-folder repeat found overlapping timings. These numbers exclude frontend painting and archive expansion; see the [folder comparison measurements](docs/optimization-notebook.md#review-fixes-after-0013--2026-11-09).

Opening a changed archive as a folder compares its files by content. 0.0.18 made that content a SHA-256 of each member's extracted bytes, rather than the archive's stored CRC-32: a 5,000 × 2 KiB zip pair went from **3.4 to 46.9 ms** and a 32 × 2 MiB pair from **2.9 to 113.2 ms**, with tars 1.4–2.8× slower. Two zips, each at most 64 MiB, now skip members whose stored bytes match: **45.2 → 4.5 ms** and **111.8 → 7.2 ms** in six alternating pairs. A larger pair is listed one archive at a time as before, so it holds half the memory: two 200 MiB zips took 236 ms and 199 MiB of peak growth, against 71 ms and 399 MiB if paired. Small-member tars went 37.8 → 34.2 ms (gzip) and 29.7 → 25.6 ms (Zstd). A zip pair repacked at another level, where every member is still decompressed, stays at 43 and 135 ms. Other 0.0.18 hardening costs: Lenz Code's PostgreSQL syntax check about **1 → 30 µs** (a 256 MiB-stack parser thread), folder listing inside Git **+2.3 ms** per repository level, and loading an SVG comparison **+2.4 ms** to keep its source. These are core timings without frontends; see the [archive and hardening measurements](docs/optimization-notebook.md#0018-hardening-costs-and-zip-member-comparison--2026-11-20).

In a shared-core release fixture with 5,001 branches and 25 worktrees, incremental loading reduced first-comparison readiness from 114 to 10 ms and first-branch readiness from 105 to 35 ms (six samples). The sidebar initially retains 20 branches and offers **Load more**; worktree details finish in the background. These timings exclude frontend painting and GitHub access; see the [repository loading measurements](docs/optimization-notebook.md#2026-10-17-incremental-repository-loading-and-pr-reading).

The maintainer accepted about 7.5 MiB more settled GUI RSS and 0.05–0.07 seconds more startup CPU on the Linux software-rendered fixtures after checking the changes on Linux. Most extra repository RSS is one additional window-sized graphics allocation; hardware-rendered memory use remains unverified.

Lenz Code/Diff sharing checks on this Linux experiment measured 35.8→35.1 ms to observe Lenz Code window, 36.3→37.3 ms for Diff, and 6.0→6.4 ms to TUI content (16 alternating pairs). These GUI endpoints precede first paint and cannot replace the table above. Timing repeats found no consistent regression; see the [shared-feature verification](docs/shared-features-performance.md) for memory, stress and limits.

The bottom commit-panel checks measured GUI alternating scroll feedback at 11.89→11.93 ms and TUI feedback at 0.486→0.451 ms. Hardware-rendered log first paint measured 137→134 ms; 15-minute GUI/TUI runs passed with comparable memory growth and matching GPU allocation plateaus. See the [panel verification](docs/commit-panel-performance.md) for startup, Find, memory, stress, and measurement limits.

The dependency refresh measured Lenz Code GUI startup at 163.57→163.75 ms to the
first received client image and TUI content at 7.695→7.981 ms in alternating
release runs. Both full suites passed 75 cases. These startup endpoints differ
from the historical content-frame figures above; see the
[refresh measurements](docs/performance.md#dependency-refresh-2026-10-18) for
memory, repeated outliers and the slower image microbenchmark.

Lenz Code editor-polish checks measured ordinary GUI editing at 191.67→191.85 MiB settled RSS
and TUI input feedback at 0.726→0.699 ms in three alternating release pairs. The full local gate
and private-display editing checks pass; see the [editor-polish experiments and limits](docs/optimization-notebook.md#editor-polish-and-bounded-markdown-work--2026-10-29).

Lenz Code theme-chooser parity measured GUI first client image at 157.02→154.04 ms,
menu feedback at 25.11→23.39 ms and RSS at 173.61→173.44 MiB in seven alternating
release pairs. See the [theme checks](docs/code/performance.md#theme-chooser-parity-2026-10-18)
for terminal measurements, actual input and short stress limits.

Lenz Code toolbar/status checks repeated the GUI comparison at 157.35→159.47 ms
first client image and 24.13→24.40 ms menu feedback; TUI source receipt was
8.88→8.80 ms. Pair variation includes zero timing difference. Initial GUI RSS
rose slightly while sustained RSS settled below baseline in both rounds; see the
[chrome measurements](docs/code/performance.md#reader-chrome-parity-2026-10-18)
for the complete results and 60-second status/copy/resize checks.

Lenz Code trackpad/progress checks measured first content at 126.78→126.65 ms in
four alternating release pairs, with comparable scrolling and memory during a
2,001-file Ruby project load. See the [scrolling checks](docs/code/performance.md#trackpad-scrolling-and-indexing-progress-2026-10-21)
for server setup, repeated measurements and unverified native macOS behavior.

Diff and Lenz Code now share GUI wheel conversion and fractional-step handling. Final
release pairs measured wheel feedback at 27.04→27.23 ms for Diff and 25.53→26.11 ms
for Lenz Code; see the [shared scrolling checks](docs/code/performance.md#shared-gui-wheel-input-2026-10-21)
for startup, repeated timing variation, memory, short stress and native-platform limits.

On a pinned large Discourse Rails checkout, optional project/tooling-gem exclusions reduced Ruby LSP 0.26.11
readiness from 13.20 to 10.67 seconds (19.2%) and peak combined core/server RSS from 748 to 648 MiB.
Project-file exclusions remain opt-in; tooling-gem exclusions now default on and can be disabled. See the [Rails indexing experiment](docs/code/performance.md#large-rails-indexing-experiment-2026-10-21)
for configuration, rejected approaches and the Linux-only measurement limits.
An [editor-practices follow-up](docs/code/performance.md#editor-lsp-practices-trial-2026-10-21) kept default
project-file coverage and excluded tooling gems only: readiness measured 13.33→11.94 seconds (10.4%), with one server
reused across 1,062 file switches in a 30-second shared-core check.
The implemented [project settings check](docs/code/performance.md#project-scoped-lsp-settings-2026-10-21)
measured default readiness at 13.86→13.78 seconds and the new binary's scoped tooling profile at 12.92 seconds
(6.2% below its defaults). The full local gate passed; native macOS remains unverified.

An isolated [persistent-index experiment](docs/code/performance.md#persistent-index-prototypes-2026-10-21)
made the complete local declaration index available in 7.89→0.49 seconds on reopening Discourse,
with Ruby LSP readiness at 14.45→13.55 seconds and sampled CPU time at 22.67→13.95 CPU-seconds.
Those were prototype measurements: combined startup peak RSS was 26.7 MiB higher;
metadata-only validation and simple Ruby gem-record replay failed correctness checks.

The shared [checkout recovery fix](docs/code/performance.md#checkout-and-watcher-recovery-2026-10-21)
now refreshes local declarations and Ruby LSP after directory changes or lost watcher events.
In a live Discourse A → B → A test, affected-directory declarations recovered in about 0.11 seconds;
simulated event loss required a full background rebuild of about 7.6 seconds. Default Ruby LSP startup
measured 12.83→12.61 seconds; this fixes stale results without introducing the experimental cache.

Saved declaration reuse and Ruby tooling-gem exclusions now have **On/Off** controls in F2 and the shared
command menu, alongside **Rebuild Project Index**. Both optimizations default on; explicit Ruby settings
take precedence. In the [implemented settings comparison](docs/code/performance.md#configurable-index-reuse-and-rebuild-2026-10-21),
reopening Discourse completed local declarations in **8.12→0.52 seconds**, Ruby LSP reached Ready in
**14.05→11.61 seconds**, and peak combined RSS measured **727→682 MiB**. First-time Ruby startup measured
**12.07 seconds**. Cache-only mode retained higher combined RSS; see the report for that tradeoff, frontend
repeats and unverified native macOS behavior. [Controls and settings](docs/code/providers.md#saved-declarations-and-rebuilding).

The [cross-language check](docs/code/performance.md#cross-language-index-validation-2026-10-21) covers all nine
other declaration grammars. On generated 1,200-file corpora, saved declarations complete in **21–23 ms**,
versus **164–347 ms** with reuse disabled (three samples per case). First-time cache creation adds **5–16 ms**.
Ten real-server scenarios pass definition, changed-content, rebuild and opt-out checks. These are local-index
timings and focused semantic checks; full language-server indexing and native macOS performance remain separate.

Since 0.0.26 the saved index is written every five seconds while a folder is still being indexed, a new release
keeps it unless the declaration extractor or a dependency changed, and two of the three background workers parse
each chunk. In the [saved-index and two-worker comparison](docs/code/performance.md#saved-index-kept-and-two-index-workers-2026-12-05),
a first open of 5,123 Rust files reached a complete index in **7.87→4.44 seconds** (medians of five), and an open
after closing six seconds into indexing in **7.5→2.7 seconds**. Peak RSS after the first open of a 548-file folder
with very large files rose **58–59→75–78 MiB**, an accepted tradeoff. The apps' frames while indexing, a slow disk
and native macOS remain unmeasured.

Further [isolated experiments](docs/code/performance.md#further-indexing-experiments-2026-10-21) reduce
content-validated overflow recovery **5.50→0.81 seconds**, but extra directory scanning regresses routine
updates. A lighter saved-index path improves isolated local indexing **250→237 ms**. A retained Ruby-server
helper reduces checked reconnect **12.33→0.96 seconds**, at about **699 MiB** idle residency. These prototypes
are recorded separately from the implementation below; the lighter cache path and retained-server helper
remain deferred.

The implemented [overflow recovery](docs/code/performance.md#content-aware-overflow-recovery-2026-10-21)
reuses existing background index reads to skip Ruby LSP notifications for unchanged contents. On Discourse,
three paired runs improve recovery through exact semantic checks **5.56→1.14 seconds** (about **4.9×**),
with ordinary directory updates **0.58→0.50 seconds**. The existing saved-index toggle disables this filtering,
and explicit rebuild remains available in both frontends. Cold server indexing remains around **11–12 seconds**;
the report includes repeat measurements, the small retained-digest memory cost and unverified native macOS behavior.

The [editor Find update](docs/research/editor-feedback-setup-search-validation.md) measures completed hot
scans over 100,000 ASCII lines at **7.17→1.97 ms** for an absent literal and **16.19→1.48 ms** for a sparse
case-sensitive literal. Dense, Unicode and regex cases remain comparable in three normal-release process
pairs. These are matcher/collection timings, excluding document loading and frontend presentation.
Three standalone TUI release pairs measure completed Find and reveal at **9.88→3.45 ms** on the
100,000-line fixture, with exact selection, resize, terminal-restoration and sustained-work checks.

See the [performance overview](docs/performance.md) for method and accepted costs, and the [benchmark guide](docs/benchmarking.md) to run the suite yourself.

## Documentation

| Guide | Covers |
|---|---|
| [Lenz Code](docs/code/README.md) | Navigation, search, splits, Markdown and language-server controls |
| [Terminal Lenz Code](docs/code/tui.md) | Lenz Code TUI controls and capability limits |
| [Lenz SQL](docs/sql.md) | Connections, consoles, results, writes, schema compare and limits |
| [Command family](docs/launcher-trial.md) | How `lenz` dispatches to the four apps, migrating 0.0.1 commands, and the trial record |
| [Lenz Code performance](docs/code/performance.md) | Startup and memory measurements, raw samples and limits |
| [Terminal frontend](docs/tui.md) | TUI controls, architecture and capability limits |
| [Markdown Preview](docs/markdown.md) | Source, Inline and Side by side views and source fidelity |
| [Themes](docs/themes.md) | Built-in themes, system following and the custom theme format |
| [Crash reporting](docs/crash-reporting.md) | Report locations, retention and issue drafts |
| [Performance](docs/performance.md) | Current GUI/TUI results, method and accepted costs |
| [Benchmark guide](docs/benchmarking.md) | Running and comparing the performance suite |
| [Optimization notebook](docs/optimization-notebook.md) | Techniques kept, rejected and still untried |
| [Release checklist](docs/release-checklist.md) | Packaging and the manual release walkthrough |
| [Design research](docs/research/README.md) | Initial toolkit, git, diff/merge, encoding and packaging research |
| [All docs](docs/README.md) | Index of the guides and design records |

## Contributing

Checks run locally: `scripts/ci-local.sh` runs clippy with warnings as errors, the panic-site ratchet, every test suite and the release size check (`--old-git` adds the git 2.30 tests in podman or docker). Enable it before every push with `git config core.hooksPath .githooks`. `python3 scripts/capture-screenshots.py --xvfb /path/to/Xvfb` regenerates the Diff screenshots (Catppuccin Mocha) on a private display, from disposable demo files. Add `--code`, `--code-tui`, `--sql` and `--sql-tui`, each with its release executable, for Lenz Code and Lenz SQL, and `--only NAME…` to take some of them.

On Linux, local CI runs under a child-reaping supervisor so detached tools cannot
accumulate exited processes when the container's PID 1 does not reap them. Fixture
Git commands keep maintenance synchronous. For an individual validation command,
use `python3 scripts/reap-children.py -- <command>`. It reports collected orphaned
children and fails if lingering processes require forced cleanup; see the
[process cleanup guide](docs/benchmarking.md#validation-process-cleanup).

## Licence

The app (`crates/app`) and its shared content crate (`crates/content`: decoding, line offsets, syntax highlighting, themes) are MIT; the diff engine (`crates/engine`) is Apache-2.0 and contains ported IntelliJ Community code (see its NOTICE). Darcula and Light follow IntelliJ's schemes (JetBrains, Apache-2.0); additional base colors adapt Omarchy and upstream editor palettes under MIT. See [theme attribution](docs/themes.md) and [third-party theme notices](LICENSE-THEMES). The Markdown reading views embed IBM Plex Sans and Literata, unmodified, under the SIL Open Font License 1.1 ([font notices](LICENSE-FONTS)). Programs in Bun are debugged with Bun's own debug adapter (MIT) and source-map-js (BSD-3-Clause), which Lenz Code embeds ([their notices](LICENSE-BUN)). Blood's grammar is [tree-sitter-blood](vendor/tree-sitter-blood/UPSTREAM.md) (MIT), and AnTT's is [Rattle's own](vendor/tree-sitter-antt/UPSTREAM.md) (Apache-2.0, Copyright 2026 Anthropic PBC).
