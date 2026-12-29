<img src="images/lenz-logo.png" alt="Lenz logo" width="96" height="96" align="right">

# Lenz documentation

Start with the [project README](../README.md) for what Lenz is and how to install it. Screenshots live in [`images/`](images/) and are regenerated with `scripts/capture-screenshots.py`.

## Guides

| Document | Covers |
|---|---|
| [Installing and building](install.md) | Packages, system libraries, terminal icons, building from source, macOS app bundles |
| [Lenz Code](code/README.md) | The editor: navigation, search, editing, project tabs, splits and Markdown |
| [Running and debugging](code/debugging.md) | Run configurations, debugging and tools, for each language |
| [Tests](code/testing.md) | Running, debugging and creating tests, for each framework |
| [Language servers](code/providers.md) | Which servers, their versions, set-up and limits |
| [Terminal Lenz Code](code/tui.md) | Its controls and capability limits |
| [Lenz Diff](diff.md) | Commands, settings, editing, merging, git difftool and mergetool |
| [Lenz SQL](sql.md) | Connections, consoles, results, writes, schema compare and limits |
| [Command family](launcher-trial.md) | How `lenz` starts the other apps, and moving from 0.0.1's commands |
| [AI features](ai.md) | Turning them on, Claude Code and pi in Lenz Code, what an agent hears, Walkthroughs and canvases |
| [Terminal frontend](tui.md) | TUI controls, architecture, verification and capability limits |
| [Markdown Preview](markdown.md) | Source, Inline and Side by side views, source fidelity and preparation limits |
| [Themes](themes.md) | Built-in themes, system/Omarchy following, custom theme format and attribution |
| [Crash reporting](crash-reporting.md) | Report locations, retention and GitHub issue drafts |
| [Release checklist](release-checklist.md) | Packaging and the manual physical-display walkthrough |
| [Domain glossary](../CONTEXT.md) | The terms used across code and docs (Change Set, Change Block, Side…) |

## Performance

| Document | Covers |
|---|---|
| [Performance overview](performance.md) | Current GUI/TUI results, measurement boundaries, accepted costs and macOS status |
| [Lenz Code measurements](code/performance.md) | Its startup and memory, raw samples, method and limits |
| [Bottom commit panel](commit-panel-performance.md) | GUI/TUI layout verification, performance comparisons and limits |
| [Benchmark guide](benchmarking.md) | Running, comparing and maintaining the performance suite |
| [Optimization notebook](optimization-notebook.md) | Techniques kept, rejected, inconclusive and untried |

Dated measurement reports and their raw evidence were retired before release; they remain in the private development history.

## Design records

- [Design research](research/README.md): toolkit, git access, diff/merge, encoding, navigation, image and packaging investigations.
