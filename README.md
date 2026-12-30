<p align="center">
  <img src="docs/images/lenz-logo.png" alt="Lenz logo" width="128" height="128">
</p>

<h1 align="center">Lenz</h1>

<p align="center">A fast, native code editor with a diff viewer, git client, merge tool and SQL client.<br>In a window or in your terminal, on Linux and macOS.</p>

![Lenz Code stopped at a breakpoint in a Ruby program, with the values of its variables beside the lines, the call stack and the local variables](docs/images/code-debugger.png)

Lenz is three apps behind one command, written in Rust. Each has a native window and a terminal version
over the same core ([what a terminal cannot do](docs/tui.md)).

| App | Command | What it is for |
|---|---|---|
| **Lenz Code** | `lenz [file-or-folder]` | Edit, run, test and debug code |
| **Lenz Diff** | `lenz diff` | Compare files and commits, browse a repository, resolve merges |
| **Lenz SQL** | `lenz sql` | Query SQLite, DuckDB, PostgreSQL and Redshift (not yet tried on a live cluster) |

Add `--tui` for the terminal: `lenz --tui`, `lenz diff --tui`, `lenz sql --tui`.

Lenz is in beta. It is developed and tested on Linux; the macOS builds (Apple Silicon) get less testing, and the
[Windows build](docs/windows.md) has not been tried on a Windows machine yet.

## Install

```sh
brew install aantoniadis/lenz/lenz      # macOS (Apple Silicon) and Linux
```

On **Arch Linux**, build the package from its PKGBUILD:

```sh
curl -LO https://raw.githubusercontent.com/aantoniadis/lenz/main/packaging/aur/PKGBUILD && makepkg -si
```

Or download a build for Linux, macOS or Windows from the [releases](https://github.com/aantoniadis/lenz/releases), and
put its programs on your `PATH`, together.

[Installing and building](docs/install.md) has the rest: apps in Launchpad, system libraries, terminal icons, building from source.

## What you get

**Lenz Code**

- Run, test and debug from the editor: it finds a project's programs and tests by itself, and each test has a button beside it.
- Completion, definitions, usages, rename, call hierarchies and problems from language servers.
- Project search and replace with a preview, split panes, project tabs, an integrated terminal (Linux), Markdown preview.
- IntelliJ or VS Code keys, optional Vim editing, 20 themes.
- Optional: [Claude Code or pi](docs/ai.md) in a panel, showing how your code works step by step in your own files. Off until you turn it on.

**Lenz Diff**

- Side-by-side or unified, with changes marked by word; move or revert single changes, with undo.
- Commit log with branch graph, file history, blame, and GitHub pull requests to read.
- Three-way merge, also as your `git difftool` and `git mergetool` ([set-up](docs/diff.md#git-difftool)).
- Compares images, Markdown and the files inside archives too.

**Lenz SQL**

- Read-only until you allow writes; writes run in a transaction that you commit.
- Completion from the schema, results as a table with sort, filter and export, schema compare.
- Twelve kinds of chart, pivot tables among them, and [dashboards](docs/sql.md#dashboards) of them: click a bar and the others filter by it.
- [Compare two results](docs/sql.md#comparing-two-results): change a query, run again, and see which rows changed, are new or are gone.
- Optional: [Claude Code or pi](docs/sql.md#work-with-an-agent) answers questions about your data with a chart. It only reads, and sees no rows of a **Production** connection until you allow it.

## Languages

| Language | Tests | Debugger | Language server |
|---|---|---|---|
| Python | pytest, unittest, Django | debugpy | Pyright |
| JavaScript, TypeScript | Vitest, Jest, Node, Bun | js-debug, Bun | typescript-language-server, typescript-go |
| Java | JUnit, TestNG | java-debug | Eclipse JDT LS |
| Kotlin | JUnit | java-debug | Kotlin LSP |
| Go | `go test` | Delve | gopls |
| Ruby | RSpec, Minitest | `debug` gem | Ruby LSP |
| C, C++ | GoogleTest, Catch2 | LLDB, GDB | |
| Rust | `cargo test` | LLDB, GDB | rust-analyzer |
| Blood | `blood test` | LLDB (programs) | Blood's own |
| Rattle | `rattle_test` | | |
| Shell scripts | Bats | | bash-language-server |
| dbt | Models and tests, v1 and v2 | | Lenz's own, and dbt 2's |

HTML, CSS and YAML have language servers too, and many more languages have syntax colours. Lenz uses the tools you have
installed, and [Language Tools](docs/code/providers.md#language-tools) installs most of the missing servers and debuggers for you. See
[running and debugging](docs/code/debugging.md), [tests](docs/code/testing.md) and [language servers](docs/code/providers.md).

## Screenshots

| | Desktop | Terminal |
|---|---|---|
| **Code** | [![Lenz Code showing a Rust file, project explorer and highlighted search matches](docs/images/code-editor.png)](docs/images/code-editor.png) | [![Terminal Lenz Code with the same project and file](docs/images/code-tui.png)](docs/images/code-tui.png) |
| **Compare** | [![Lenz Diff comparing working-tree changes, with the changed files on the left and word-level highlights](docs/images/gui-comparison.png)](docs/images/gui-comparison.png) | [![Terminal comparison with syntax highlighting and files list](docs/images/tui-comparison.png)](docs/images/tui-comparison.png) |
| **Repository** | [![Repository window with branch graph, commit log and the selected Change Set](docs/images/gui-repository.png)](docs/images/gui-repository.png) | [![Terminal repository view with the same log and Change Set](docs/images/tui-repository.png)](docs/images/tui-repository.png) |
| **Merge** | [![Three-way Merge View with Ours, Result and Theirs](docs/images/gui-merge.png)](docs/images/gui-merge.png) | [![Terminal Merge View](docs/images/tui-merge.png)](docs/images/tui-merge.png) |
| **SQL** | [![Lenz SQL with a console, its result as a table and the Database panel](docs/images/sql-editor.png)](docs/images/sql-editor.png) | [![Terminal Lenz SQL with the same console and result](docs/images/sql-tui.png)](docs/images/sql-tui.png) |

## Performance

Lenz has no web view: the windows are drawn by [GPUI](https://github.com/zed-industries/gpui), the terminal apps by
[Ratatui](https://ratatui.rs). On Linux, Lenz Code shows a 2,000-line file in under 0.2 seconds from
its start, and a small comparison in the terminal opens in 7 milliseconds with 9 MiB of memory. See the
[results, how they are measured, and what they leave out](docs/performance.md).

## Documentation

[Lenz Code](docs/code/README.md) · [Lenz Diff](docs/diff.md) · [Lenz SQL](docs/sql.md) · [Terminal apps](docs/tui.md) ·
[Themes](docs/themes.md) · [AI features](docs/ai.md) · [All guides](docs/README.md)

[Contributing](CONTRIBUTING.md) explains the checks to run before a pull request.

## Licence

The app (`crates/app`) and its shared content crate (`crates/content`: decoding, line offsets, syntax highlighting, themes) are MIT; the diff engine (`crates/engine`) is Apache-2.0 and contains ported IntelliJ Community code (see its NOTICE). Darcula and Light follow IntelliJ's schemes (JetBrains, Apache-2.0); additional base colors adapt Omarchy and upstream editor palettes under MIT. See [theme attribution](docs/themes.md) and [third-party theme notices](LICENSE-THEMES). The Markdown reading views embed IBM Plex Sans and Literata, unmodified, under the SIL Open Font License 1.1 ([font notices](LICENSE-FONTS)). Programs in Bun are debugged with Bun's own debug adapter (MIT) and source-map-js (BSD-3-Clause), which Lenz Code embeds ([their notices](LICENSE-BUN)). Blood's grammar is [tree-sitter-blood](vendor/tree-sitter-blood/UPSTREAM.md) (MIT), and AnTT's is [Rattle's own](vendor/tree-sitter-antt/UPSTREAM.md) (Apache-2.0, Copyright 2026 Anthropic PBC).
