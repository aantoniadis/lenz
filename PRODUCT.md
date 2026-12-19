# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

Developers who read and edit code, explore repositories, compare changes and resolve merges, for
long sessions, on Linux and macOS. They work in a desktop window or in a terminal, often both, and
many already use JetBrains-style diff and merge tools, Vim keys and git from the command line.

## Product Purpose

Lenz is a native code editor, diff viewer, git client and merge tool built in Rust. **Lenz Code**
reads and edits code; **Lenz Diff** compares and merges. Success is a tool that opens fast, stays
responsive on large files and repositories, and makes a change easy to read and safe to apply or undo.

## Positioning

One shared core drives a desktop adapter (GPUI) and a terminal adapter (Ratatui), with the same
operations and outcomes in both. Diff, merge, blame, themes and syntax colours are shared, so a
change looks and behaves the same in the window and in the terminal.

## Operating Context

Not a browser product: the platform value above is the closest schema value for a native desktop and
terminal application. Surfaces are the editor, project explorer, comparison (two sides with word-level
highlights and connectors), three-way merge, repository log and change sets, blame annotations, Markdown
reading views, command menus and popups, and an integrated terminal. The terminal adapter runs inside
the user's own terminal emulator and its colour capabilities.

## Capabilities and Constraints

- Themes are one shared semantic `Palette` (chrome, syntax, diff, status, terminal colours) used by
  Lenz Code, the Diff GUI and the TUI. Bundled themes, Omarchy/system following and custom TOML themes
  exist; the format is documented in `docs/themes.md`.
- Diff semantics are inserted, deleted, modified and conflict; file status is added, deleted,
  modified, renamed and conflicted. Applied changes stay visible as Applied or Undone.
- First-paint time, responsiveness and memory use are preserved; changes are measured against a baseline.
- Behaviour lives in the shared core; both adapters must expose equivalent operations.
- Terminology: Lenz Code is an editor, not a reader.

## Brand Commitments

Names: Lenz, Lenz Code, Lenz Diff. Logo at `docs/images/lenz-logo.png`. The default look follows
IntelliJ's Darcula and Light schemes; that default stays.

## Evidence on Hand

Screenshots under `docs/images/`, performance reports under `docs/`, the theme list and attribution in
`docs/themes.md`. No testimonials, customer names or pricing exist; none may be invented.

## Product Principles

1. The change is the subject: what differs must be readable before anything else.
2. Parity: the window and the terminal offer the same operations and outcomes.
3. Speed and bounded memory are features and are measured, not assumed.
4. Safe edits: applied changes stay visible and can be undone selectively.
5. Familiar affordances over novelty; the tool disappears into the task.

## Accessibility & Inclusion

Body text keeps at least 4.5:1 contrast on the editor background; comments and syntax colours keep at
least 3:1 (enforced by the shared theme tests). Diff categories should not rely on red/green hue alone.
