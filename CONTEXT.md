# Context

Lenz — a side-by-side diff viewer, git client and merge tool, a code editor (Lenz Code) and a database console (Lenz SQL), in a native window or the terminal; the diff shows the differences between two versions with IntelliJ-grade clarity.

## Language

**Comparison**:
One pairing of a left and a right version of a file, shown together.
_Avoid_: diff (overloaded — means the algorithm output too)

**Side**:
One of the two versions in a **Comparison** — the left (old) or the right (new).
_Avoid_: pane, panel (those are UI)

**Change Set**:
The collection of **Comparisons** opened at once — e.g. every file changed between two commits.
_Avoid_: patch, diff

**Source**:
Where a **Side** comes from: a git revision (commit, branch, index, working tree) or a plain file on disk.

**Archive Member**:
A file inside a changed zip or tar archive, shown as its own read-only **Comparison** under the archive's path, as if the archive were a folder.
_Avoid_: entry (tar/zip jargon)

**Folder Summary**:
A folder's changed files with the lines each added and removed, shown in place of a **Comparison** when a folder heading is chosen.

**Change Block**:
A contiguous run of lines that differ between the two **Sides** — inserted, deleted, or modified.
_Avoid_: hunk (hunk includes context lines in unified-diff format)

**Inline Change**:
A word- or character-level difference inside the lines of a modified **Change Block**.

**Whitespace Mode**:
How whitespace counts when comparing **Sides**: **Default** (exact), **Trim** (leading/trailing whitespace ignored), **Ignore** (all whitespace ignored), **Ignore + trim chunks** (Ignore, and whitespace-only edges of a **Change Block** dropped).
_Avoid_: ignore policy, comparison policy

**Ignore Case**:
A toggle, combinable with any **Whitespace Mode**, under which differences only in letter case are not differences at all.

**Highlight Level**:
How finely a modified **Change Block** is refined: **by word** (default), **by character**, or **by line** (no **Inline Changes**).
_Avoid_: granularity, highlight policy

**Ignored Change**:
A **Change Block** whose Sides are equal under the current **Whitespace Mode** / **Ignore Case** — still shown, but faded.

**Connector**:
The visual band linking a **Change Block** on the left **Side** to its counterpart on the right.
_Avoid_: ribbon, curve

**Scroll Mode**:
How the two **Sides** move together when scrolling. One of **Shared** (default — both Sides follow one position; a Side pauses while the other passes lines it lacks), **Aligned** (matching lines stay level while each Side scrolls its own lines), **Padded** (**Filler Rows** keep Sides aligned row for row), or **Independent** (each Side scrolls on its own; the other never moves). Sideways, both Sides move together in every mode but Independent.
_Avoid_: sync mode, alignment mode

**Filler Row**:
An empty row inserted into one **Side** in **Padded** mode so a **Change Block** lines up with its counterpart.
_Avoid_: spacer, padding line

**File Navigator**:
The list of a **Change Set**'s **Comparisons**, grouped by directory, used to move between files.
_Avoid_: file tree, sidebar (UI placement, not the concept)

**Collapsed Region**:
A run of unchanged lines hidden behind a single "N unchanged lines" row, leaving a few context lines around each **Change Block**.
_Avoid_: fold, hunk context

**Blame Annotation**:
Per-line attribution shown beside a git-backed **Side**: which commit, author and date last changed that line, or "Not committed".
_Avoid_: annotate (IntelliJ's verb), blame gutter

**Folded Change Block**:
A **Change Block** the user has folded to a single row on both **Sides** (to set aside what they've reviewed); unfolding shows it again. Distinct from a **Collapsed Region**, which hides unchanged lines.
_Avoid_: collapsed block, hidden change

**Changed Region**:
In a **Comparison** of two images, one area of differing pixels; the image counterpart of a **Change Block** (next/previous change steps through them).
_Avoid_: hunk, diff area

**Viewed Mark**:
A reviewer's personal note that a file of a pull request has been looked at, kept locally; it lapses when the file changes again.
_Avoid_: reviewed, approved (those are GitHub review states Lenz never sets)

**Merge View**:
The 3-way view for resolving a conflicted file: the **Ours** and **Theirs** versions either side of the **Result**, the common **Base** on a toggle.
_Avoid_: merge editor, conflict editor

**Overview**:
The repository view showing Branches, History, Files and a diff preview, where the user chooses what to look at.

**Focus**:
The view for working through one selection: Files and the diff with navigation and diff options. Branches and History are hidden; Esc or Overview returns to the **Overview** at the same place. A window without a repository is always in Focus.
_Avoid_: Focus Mode, zen mode

**Diff Layout**:
How a **Comparison** is laid out: **Split** (the two **Sides** next to each other) or **Unified** (one column).
_Avoid_: presentation (that is Markdown Source / Preview), view mode

**Markdown Source**:
The ordinary text comparison of a Markdown file, with every source change visible. Selected with **Source** in the diff header.

**Preview**:
The rendered reading view of a Markdown comparison, in one of two layouts: **Inline** (changes marked in one column, removed words struck in place) or **Side by side** (the two **Sides** rendered next to each other). Change bars mark each changed block, and every source change stays reachable.
_Avoid_: Rendered (the code's internal name), reading mode

**Selection Title**:
The human name of what a view compares: `main ~ feature/x`, `v0.1.0 (a1b2c3d)`, `#12 Title`.

**Conflict**:
In a **Merge View**, a run of lines both sides changed differently from the **Base**; unresolved until the user accepts ours, theirs, both, or keeps the base. Changes made on one side only (or the same on both) are non-conflicting and start applied in the **Result**.
_Avoid_: hunk, merge conflict region

**Result**:
The middle pane of a **Merge View**: the file being written — the **Base** with non-conflicting changes applied and each **Conflict** as resolved.
_Avoid_: output, merged file (that is git's `$MERGED`, which the Result is saved to)

**Conflicted File**:
A path git left unmerged after a merge, rebase, cherry-pick, revert or stash pop. Opens in a **Merge View** when its versions are text, otherwise in a **Version Picker**; a submodule is shown but resolved with git.
_Avoid_: unmerged path, conflict file

**Conflict List**:
The **Conflicted Files** of the merge, rebase, cherry-pick, revert or stash pop in progress, reached from the **Conflicts** entry at the top of the sidebar and shown in the **File Navigator** with each file's kind and whether it is unresolved, saved clean or marked resolved.
_Avoid_: conflicts set, unmerged list

**Version Picker**:
The view for a **Conflicted File** that can only be resolved whole (binary, symlink, deleted on one side, undecodable or very large): one row per available version — Base, Ours, Theirs, or Keep / Delete — each with a preview and **Take**. The version taken is its **Result**.
_Avoid_: binary merge dialog, side chooser

**Repository Window**:
The Lenz window for browsing a repository, shown as the **Overview** or **Focus**. Commands that name what to compare (`lenz A B`, `git difftool`) open it in **Focus**; `lenz log` opens the **Overview**.
_Avoid_: log window, git window, main window

**Change Set Picker**:
The Branches and History panels of the **Overview**, where the user chooses what to compare: a sidebar of places changes come from (local changes, branches, linked worktrees, stashes, pull requests) and the commit log with its branch graph. Selecting entries there picks a **Change Set**.
_Avoid_: source list (**Source** is one **Side**'s origin), history panel


**Project Tab**:
One project open in a Lenz Code window or terminal: its own folder, tabs, explorer, language servers and drafts, independent of the window's other project tabs. Shown one at a time, or **Side by Side** as columns.
_Avoid_: workspace (that is the saved tab/place state of one project), independent view (the terminal's older name for it)

**Format Selection**:
Formatting only the selected JSON or XML in place, by the file's type or, in any other file, by what the selection starts with.
_Avoid_: reformat (IntelliJ's verb)

**Connection**:
One database Lenz SQL can open, as listed in `connections.toml`: a kind (SQLite, DuckDB, PostgreSQL or Redshift), where it is, and how to sign in. Opened read-only until **Write Mode**.
_Avoid_: data source, database (that is what the Connection reaches), session (that is one open link to it)

**Console File**:
A `.sql` file belonging to one **Connection**: by its folder under Lenz SQL's consoles folder, or by the choice made for any other `.sql` file. Edited by Lenz Code; running it sends its statements to that Connection.
_Avoid_: notebook (cells; superseded), worksheet, query tab

**Results Pane**:
The pane under the editor that shows the active **Console File**'s last run, one tab per statement, as a table (or a chart) of fetched rows.
_Avoid_: grid (the table inside it), output, data view

**Database Panel**:
Lenz SQL's left panel, in place of Lenz Code's explorer: each **Connection** with its **Console Files** and its schema.
_Avoid_: schema browser, explorer (Lenz Code's file tree)

**Run Gutter**:
The column beside a **Console File**'s text with a control on each statement's first line: run it, then its last outcome.
_Avoid_: run marker, play button

**Write Mode**:
A **Connection** reopened writable by Allow Writes, its statements in one explicit transaction until Commit or Rollback; it ends on reconnect, Read-Only or restart.
_Avoid_: unsafe mode, edit mode

**Production Tag**:
A **Connection**'s mark (`production = true`) that shows it in the error colour and asks for its name before **Write Mode**.
_Avoid_: prod flag, danger mode

**Run Configuration**:
A saved way to start a program or tests from Lenz Code: its **Framework** and that framework's settings, found in the
project or written in its `.lenz/run.toml`. Run starts it; Debug starts it under its **Debugger**.
_Avoid_: launch config, target

**Compound**:
A **Run Configuration** that starts several others together; it has no program of its own.
_Avoid_: group, multi-run

**Framework**:
What a **Run Configuration** runs with: a Rails server, RSpec, a command. It decides the settings it has and the command
it becomes.
_Avoid_: kind (that is the file's key), type, runner

**Tools**:
What a project's programs, tests and language server run with: for each language the version and the **Test Runner** the user
chose, or **Automatic**, what Lenz finds by itself. A choice is the user's and is not kept in the project.
_Avoid_: SDK, interpreter, environment (that is a process's variables)

**Test Runner**:
The **Framework** that runs a project's tests (pytest, Vitest) where its language has several. What its command **starts
with** can be the user's own.
_Avoid_: test framework, test command

**Debugger**:
The tool that stops a program for Lenz. Most languages have one: Ruby's is the `debug` gem, Go's is Delve,
Python's is debugpy, Java's and Kotlin's is java-debug, JavaScript's is js-debug, or Bun's own where Bun runs the program, and Rust's,
Blood's, C's and C++'s is LLDB, or GDB when the user chooses it (not for Blood).
_Avoid_: adapter (that is a part of one), debug server

**Adapter**:
The part of a **Debugger** that Lenz starts and speaks to when the program does not serve it itself: debugpy's asks Lenz
for the program's tab.

**Breakpoint**:
A line of a file where the debugger stops the program; it follows its line as the text is edited. Not yet set while
its file is not loaded.
_Avoid_: stop point

**Debug Session**:
One program run under the debugger, from Debug to its end: where it stopped, its frames, variables, watches and
console. Several can be open; the **Debug View** shows one. The last one stays readable until the next Debug.

**Execution Point**:
The line of the selected frame where a stopped program is, marked ➤ in the gutter.
_Avoid_: current line (that is the caret's)

**Debug View**:
The results panel's list of a **Debug Session**: frames, variables, watches and the console, with the debugger's
controls in its heading.
_Avoid_: debug tool window, debug panel

**Saved Chart**:
A query and how to draw it, kept as an ordinary `.sql` file whose comment lines hold the title and settings.
_Avoid_: widget, visualization, question

**Pivot Table**:
A chart kind that is a table: totals of the fetched rows by one to three columns down the side and one across the top.
_Avoid_: cross-tab, matrix, summary table

**Comparison**:
A result tab with the rows that differ between two results already fetched, one before and one after.
_Avoid_: diff (that is Lenz Diff's), Compare Data (that is two whole tables), Compare Schemas

**Dashboard**:
A page of **Saved Charts** read together, with what is pointed at or picked in one shown in all.
_Avoid_: report, board (that is its code's name)

**Pick**:
A place of one chart in a **Dashboard** that the other charts are filtered by, on the rows already read.
_Avoid_: filter (that is the grid's), selection (that is the chart with the keys)

**Palette**:
The seven colours a chart takes for its series, in order. A single series can have a colour of its own instead.
_Avoid_: theme (that is the whole window's)

**Plan**:
How a database carries out a statement, as a result tab: expected, or measured by running it once.
_Avoid_: explain, query tree, execution plan

**Step**:
One thing a **Plan** does, such as reading a table, joining or sorting, with its place in the statement when that is certain.
_Avoid_: node, operator

**Agent Console**:
The file `agent.sql` of a **Connection**, where the SQL of an agent's answers goes, beside their results.
_Avoid_: chat, scratch file

## Relationships

- A **Change Set** holds one or more **Comparisons**
- A **Comparison** has exactly two **Sides**, each from one **Source**
- A **Comparison** has zero or more **Change Blocks**; a modified **Change Block** has zero or more **Inline Changes**
- Each **Change Block** has exactly one **Connector**
- A **Console File** belongs to exactly one **Connection**; a **Connection** has one or more **Console Files**
- The **Results Pane** shows the last run of the active **Console File**
- A **Plan** has one or more **Steps**, and is of one statement of a **Console File**
- A **Dashboard** has one or more **Saved Charts**, of one or more **Connections**; a **Saved Chart** can be in several
- A **Run Configuration** has one **Framework**; a **Debugger** serves every framework of its language
- A **Compound** lists one or more **Run Configurations** of programs, none of them tests or another **Compound**
- A **Debug Session** runs one **Run Configuration** and sends its **Debugger** each **Breakpoint** in a file it reads; a stopped one has an **Execution Point**
- A **Repository Window** shows one **Change Set** at a time, picked in its **Change Set Picker** (in the **Overview**) or given on the command line

## Flagged ambiguities

- "diff" used for the tool, the algorithm output, and a single file view — resolved: tool is "the viewer", output is **Change Blocks**, single file view is a **Comparison**.
