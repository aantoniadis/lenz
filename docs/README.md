<img src="images/lenz-logo.png" alt="Lenz logo" width="96" height="96" align="right">

# Lenz documentation

Start with the [project README](../README.md) for installation and usage. Screenshots live in [`images/`](images/) and are regenerated with `scripts/capture-screenshots.py`.

## Guides

| Document | Covers |
|---|---|
| [Code Reader](code/README.md) | Desktop code browsing, navigation, search, splits and language servers |
| [Lenz SQL](sql.md) | Connections, consoles, results, writes, schema compare and limits |
| [Command-family trial](launcher-trial.md) | Building and using the Reader/desktop Diff/terminal Diff launcher |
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
| [Reader measurements](code/performance.md) | Reader startup and memory, raw samples, method and limits |
| [Bottom commit panel](commit-panel-performance.md) | GUI/TUI layout verification, performance comparisons and limits |
| [Benchmark guide](benchmarking.md) | Running, comparing and maintaining the performance suite |
| [Optimization notebook](optimization-notebook.md) | Techniques kept, rejected, inconclusive and untried |

Dated measurement reports and their raw evidence were retired before release; they remain in the private development history.

## Design records

- [Design research](research/README.md): toolkit, git access, diff/merge, encoding, navigation, image and packaging investigations.
