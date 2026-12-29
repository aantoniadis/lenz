# Lenz Diff

Compares files, folders, revisions and archives, browses a repository, and merges. It is `lenz diff`, in its own window,
and `lenz diff --tui`, in the terminal ([its controls and limits](tui.md)).

## What it does

- **Compare** files, directories, revisions, the index or the working tree, with word/character/line highlighting, whitespace and case modes, three scroll modes, syntax highlighting, sticky scroll (the enclosing declarations stay pinned at the top of each pane) and blame annotations.
- **Apply changes**: move Change Blocks with ≫ / ≪ and revert hunks. Changes stay as a draft until you save. Every applied change stays visible as Applied or Undone, with selective Undo.
- **Browse** the repository: commit log with branch graph, file history (`--follow`), Change Set search and read-only GitHub pull requests with descriptions and review threads.
- **Merge**: a three-way Merge View, a Conflict List for whole merges/rebases/cherry-picks, and a Version Picker for binary files. The Merge View applies every non-conflicting change as soon as it opens and never drops a conflict: an insertion or deletion that could equally sit right before the other side's change (repeated lines) is a conflict, as git makes it. When git finds conflicts in a file the Merge View settles completely, a notice says so.
- **Images**: two-up, swipe, onion skin and difference modes, with zoom and opacity. An SVG opens as its rendering and adds **Source**, its line diff with find and copy, because scripts, links and text (Lenz loads no fonts) draw nothing; an SVG that cannot be drawn shows its text with the reason. A comparison is called identical only when its bytes are.
- **Archives as folders**: a changed `.zip` or tarball (`.tar`, `.tar.gz`/`.tgz`, `.tar.bz2`, `.tar.xz`, `.tar.zst`) is listed as a folder of the files that changed inside it, each with its own comparison. Archives inside archives open too. RAR is shown as a binary file.
- **Folders**: a folder heading in Files collapses and expands with its arrow; archives start collapsed with their file count. A click on a folder's name shows its **Folder Summary**: the folder's changed files with the lines each added and removed.
- **Scrollbars**: each Side, the unified pane, each Merge View pane and the Markdown preview has an IntelliJ-style scrollbar: drag the thumb, click the track to page, and click a coloured mark to go there. Marks show unresolved conflicts, the current Change Block, find matches and the other Change Blocks, the most important winning where they meet; the preview's has no marks. The terminal app draws it as one column; see [terminal differences](tui.md#differences-from-the-gui).
- **Markdown Preview**: an Obsidian-like reading view (callouts, properties, highlights, tags, wiki links, footnotes, local images), Inline with removed words struck in place or Side by side, with change bars beside each changed block; every source change stays reachable. The terminal app shows it too, with images as real pixels in kitty and Ghostty.
- **Themes**: 20 bundled dark/light palettes, including Lenz's own Strata and Slate pairs, Nord, Everforest, Kanagawa, Dracula, One Dark, Rosé Pine, Flexoki and Solarized; system/Omarchy following and custom TOML themes. See the [theme list](themes.md).
- **Safe writes**: atomic, keeping encoding, BOM and file mode, and never over a file that changed on disk since Lenz read it or one you can't write. Saved lines take the file's line ending: a file with mixed endings is saved with the one most of its lines use (Lenz Code keeps each line's ending exactly). A lone carriage return isn't a line break, so a classic Mac OS file shows as one line.

## Usage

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

The terminal frontend has the same top bar, headings, status bar, menus and palette, with terminal-specific keys (`:` or F10 commands, Alt+0 Focus, F8 switches independent views, F6 moves between panes, Ctrl-Q quits). Clipboard uses OSC 52 and images render as terminal cells. See [terminal controls and capability limits](tui.md).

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

A panic saves a local diagnostic report. **Report last error** in either command menu, or `lenz diff report --last` / `lenz diff --tui report --last`, opens an editable GitHub issue draft; `--print` shows the report location and link instead. The draft holds metadata only and uploads nothing. See [crash reporting](crash-reporting.md).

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
