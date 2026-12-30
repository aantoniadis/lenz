# Lenz SQL

Lenz SQL is a database console in the Lenz family: SQL files in Lenz Code's editor, run against a connection, with
the results in a pane under the editor. It has a desktop window (`lenz sql`, installed as `lenz-sql`) and a terminal
app (`lenz sql --tui`, `lenz-sql-tui`) over the same core, so every command below works in both; where keys or
looks differ, the [terminal guide](tui.md) says so and lists every detail and limit.

It reads SQLite files, DuckDB files through your own `duckdb` CLI, PostgreSQL servers, and Redshift clusters (built
from AWS's documentation and **untested against a live cluster**). Every connection opens read-only.

## First steps

1. Start it with `lenz sql`, or `lenz sql path/to/file.sql` to open a file.
2. Pick a kind of database on the start screen, or press F7 and choose **Add Connection…** (or the + in the Database
   panel's title). Change the kind with Left/Right (or click it), fill in its fields (Tab moves between them; on a server, F4 or Alt+Down in **Database** lists
   the server's databases to choose from), press **Test**, then **Save**. The connection appears in the **Database panel** on the right with an empty
   `console.sql`.
3. Type a statement in the console and press Ctrl+Enter (F9 in the terminal) to run the statement at the caret, or
   Ctrl+Shift+Enter (Shift+F9) to run the whole file. Stop is Ctrl+F2. With the caret inside a CTE or subquery, a
   short list asks whether to run the whole statement, the CTE or the subquery.
4. To browse a table, select it in the Database panel and press F4 (or double-click it).

Every text field (the form's, Export's file, Compare's folder, Allow Writes' name and the filters) edits like Lenz
Code's: arrows and Home/End move the caret (Ctrl by word), Shift selects, a click places the caret, a double click
selects a word and a drag selects; Ctrl+A, Ctrl+C, Ctrl+X and Ctrl+V work, and a pasted line break is dropped. The
password shows as dots and is never copied.

Connections are kept in `$XDG_CONFIG_HOME/lenz-sql/connections.toml`, which you may also edit by hand (F7 →
**Reload Connections**). Passwords never go into that file: a server connection keeps its password in the OS keyring
(service `lenz-sql`), in a `secrets.toml` beside it readable by you only, or nowhere. TLS defaults to verify-full.

## Consoles and the Database panel

A **console file** is an ordinary `.sql` file in the connection's folder under
`$XDG_DATA_HOME/lenz-sql/consoles/`; its folder decides its connection. Lenz Code edits, saves and closes it, with
completion from the connection's schema. **New Console** (F7) adds another. Any other `.sql` file asks once which
connection it uses.

The **Database panel** lists each connection with its consoles and its schema (tables and views with their columns
and types), read when you first expand it and again on **Refresh Schema**. Alt+1 shows it or hides it; its left edge
drags its width. Each kind of row has its own icon: schemas muted, tables in the theme's accent, views apart from
tables, and each column by its type (number, text, date/time, boolean, JSON or other structured, binary), in the
colour of that kind of literal, with the type dimmed at the row's end.

To find a row, type in the panel, press Ctrl+F there, or click the magnifier (`/` in the terminal) in its title: a
filter field opens above the rows, and the panel shows the connections, consoles, tables, views and columns whose
names contain the text (ignoring case), with the nodes that hold them opened and the matched letters highlighted. A
table that matches but has no matching column stays closed; open it to see all its columns. Up and Down move among
the rows shown, a click selects one, and Enter ends the filter on the selected row, shown in the whole tree and opened
there. Esc or the × clears the filter and returns to the tree and the selection from before. Only schemas already
read are searched: the filter does not read a schema, so expand one (or Refresh Schema) first.

To change a connection, right-click its row (or press Shift+F10 on it) for its menu: **Edit Connection…**,
**Connect**, **Disconnect** (it stays closed until you connect it, expand its Schema or change its access), **New
Console**, **Refresh Schema**, **Choose Schemas…** (tick the server schemas the panel shows), **Allow Writes…**,
**Read-Only**, **Delete Connection…** and **Import CSV as New Table…**. A table's row menu adds **Open Table**,
**Object Details** (columns, keys and indexes, and DDL, a page each, the DDL highlighted; F3), **Generate SELECT /
INSERT / UPDATE / DELETE / DDL** and **Import CSV…**. **Find Table or Column…** (F7) searches every schema read so
far. The pencil at the end of a connection's row (under the pointer, or on the selected row) and F2 open its form
directly. A connection that could not be opened has a red `!`, and the reason on the line under it; Enter or a click
on that line shows it in full. A column's row notes its place in the primary key or the table it references. The panel's title has
**Refresh Schema**, **Collapse All**, **Find**, **Add Connection** and hide.

**Schema Diagram** (F7, or **Diagram** in the top bar; again closes it) draws the connection's tables over the
window, placed by their foreign keys: a table stands right of the tables it references, a line joins each reference's
column to the key it references, and tables with no reference stand under the rest. The tables most referenced each
have a colour, which their lines and the references to them share. A schema of more than 24 tables opens with the
tables' names alone.

| In the diagram | Pointer | Key |
| --- | --- | --- |
| Light a table's relations, the rest quieter | point at it, or click it | arrows, Home, End |
| Open the table as a table view | double click | Enter |
| Move a table / the canvas | drag it / drag an empty place | |
| Scroll / zoom at the pointer | wheel (Shift: sideways) / Ctrl+wheel (macOS: Cmd) or a pinch | `+` `-`, `0` shows all, `1` is 100% |
| Show or hide a table's columns / every table's | the arrow in its heading / **Columns** | Space / `c` |
| Step through the selected table's relations, go to the other end | Ctrl+click a reference's column | Tab, Shift+Tab, then `g` |
| Find tables by name | the find in the heading | `/` or Ctrl+F, Enter keeps what it found |
| Arrange the tables again | **Arrange** | `a` |
| Close | × | Esc |

The diagram's commands are also the first in the command menu while it is in front; other commands wait until it
closes. Closed, it keeps where the tables were put, which show their columns and the selection for the next time. It
reads up to 300 tables, each on its own, and its heading says when the schema has more. The terminal shows the same
diagram as a list ([what differs](tui.md)).

**Sessions…** lists a PostgreSQL server's sessions, to cancel a query (Enter) or end a session (Delete).
**Compare Data…** compares the selected table's rows with the same table on another connection in Lenz Diff.

## Running and results

Each statement gets a **run gutter** control on its first line: ▶ runs that statement alone, and after a run the
control shows its outcome (✓ done, ✗ failed, ○ stopped or skipped); clicking an outcome shows its result.

The **F7 menu** groups the commands under headings and narrows as you type; each row shows its key.

The **results pane** has a tab per statement of the last run, named for its table or its statement, the shown one
marked, with a × to close it, then Table | Chart, Filter, Export and Maximize. Run, Run File and Stop are at the end of the
console's tabs (in the terminal too; Stop shows while something runs). The pane's top edge drags its height and a double click there resets it; F7 has Taller, Shorter and
Reset Results Pane Height too. Each
tab is a table fetched 500 rows at a time (Fetch More, or moving past the last row), bounded at 200,000 rows or
64 MiB, with view-only sort and filter and a value viewer.
NULL is dimmed and distinct from empty text. Exact numbers (PostgreSQL `numeric`, DuckDB `DECIMAL`, integers past
64 bits) keep the digits the database printed when shown, copied and exported, and sort and chart by their value.
Select values by click, drag or Shift+arrows and copy them as
tab-separated text with Ctrl+C (with column names: Ctrl+Shift+C, `Y` in the terminal); the summary adds the
selection's count, sum, mean, least and greatest. `=` keeps the rows holding the cursor's value in its column and
`F` asks for text a column must hold; **Clear Column Filters** drops them. A right-click on a value (Shift+F10 from
the keys) opens the grid's menu. The heading's **Table |
Chart** toggle (or `c`) shows the fetched rows as a chart, guessed from the columns
the first time (keys, references and columns named as ids are left out of Y when there is another number); a side bar beside it changes the kind, X, series and Y columns, each change drawn at once, and the
Y columns are listed in their series' colours; its edge drags its width. Dates on the X axis may carry a UTC offset,
as `timestamptz` prints them; over text categories a chart draws the first 1,000 and says how many it leaves out.

A bar or line chart groups rows that share a place, as `GROUP BY` would: with several orders for each country it draws
their sum, and names the axis `sum of total`. **Value** chooses Sum, Average, Count, Count Distinct, Min or Max, or on a
line **Each Row**; **Auto** draws each row until two share a place, then sums them, or averages a column named as a rate
(`avg`, `rate`, `percent`…). Sums of whole and exact numbers keep every digit up to 38. With dates on X, **By** groups them by hour,
day, week (from Monday), month, quarter or year, in the time the rows show; a period without rows stays as a gap. A bar
chart's categories **Sort** by value or name, and **Top** keeps the greatest 5, 10 or 20 and puts the rest in **Other**.

There are twelve kinds, by their icons in the side bar (**Chart Kind…** in the F7 menu lists them with what each is for):

| Kind | Draws |
| --- | --- |
| Bar, Horizontal Bar | A bar for each category; the second has room for long names and scrolls. **Stack** puts a series column's values side by side, on each other, or as parts of 100% |
| Line, Area | Change over dates or numbers; an area stacks its series |
| Bar and Line | Two Y columns, each on an axis of its own: the first as bars, the second as a line |
| Pie, Donut | The parts of a whole, largest first; the donut has the total in its middle. Past seven, the smallest are **Other** |
| Heatmap | A shade for each pair of the X and series columns' values; scrolls when its lines do not fit |
| Number | One value; with dates on X and a **By**, the last period and its change from the one before |
| Scatter, Histogram | Points without lines; how often values occur |
| Pivot Table | Totals by one column down and another across ([below](#pivot-tables)) |

Only sums and counts have parts: stacked bars, areas, pies and donuts refuse an average, a least or a greatest value, and values
below zero where they cannot be shown, and say why.
A chart reads the fetched rows only: while the result has more, the line under it says how many it has read, and
**Fetch All** gets the rest.

**Show These Rows** opens the rows behind a part of a chart. Mark the part first: click a bar, slice, cell or point, drag
or Shift+click to mark up to another, or use the arrow keys (Shift extends; across the chart they choose one series, then
all again). The rest fades, and the pane's last row names what is marked. `r`, or **Show These Rows** there, then shows the
table with those rows alone: every row of the groups marked, in a histogram the rows whose values fall in the bins. It
runs no SQL and looks only at the rows fetched. `c` or **Show Chart** goes back to the chart with its mark, **Clear Column
Filters** shows all rows, and Escape on the chart clears the mark. A change that takes the marked places away, such as
another X column, takes the mark too.

**Keep Result** (`k`, or the pin on the result's tab) holds a result when its file runs again: it stays before the new
tabs with its rows, sort, filter and chart, so an earlier answer can be looked at beside a later one. After that run it
fetches no more rows and its cells are not edited. The same command lets it go; its × or closing the file ends it. Kept
results take 256 MiB together at most, and nothing of them is written to disk.

### Comparing two results

Does the rewritten query give the same rows? Keep a result (`k`), change the query or the data, run again and press `d`: a tab
of its own shows what is different, or **Same**. With one kept result it is the one compared; otherwise Lenz lists every
other result, those of other files and connections too, so Staging compares with Production. The one that ran first is *before*.

- **Each row has a sign**: `~` changed, `+` new, `−` gone. A changed cell shows `120 → 135`; press `v` on it for both values and the
  difference. Rows that are the same are hidden at first.
- **The line above** counts each kind. Click a count (`d` goes through them) to see those rows alone, again for all of them.
- **Rows are matched** by the primary key, else an id both have, else the first columns that name each row once, else as whole
  rows; order never matters. Click **Matched by…** (`m`) to choose the columns. A key that is there twice is told.
- **Columns are matched by name.** Those that only one result has are counted, and named in **How It Was Compared** (F7).
- Values are compared as values: `1.0` and `1.00` are the same number, and NULL is not empty text. **Ignore Differences Under…**
  leaves out small ones, such as 0.01.

It compares the rows fetched and says so when there are more. Sort, filter, Copy, **Export** (each changed column before and after)
and **Ask Agent About This** work on it; the agent gets values only when both connections let it see rows. Large results
are compared in the background, and Stop ends that.

### Why a statement is slow

**Explain Plan** (F7) shows how the database would carry out the statement at the caret, without running it. **Run and
Explain** runs it once and measures every step. Both open a tab beside the results and write on the statement itself:

```text
from orders o    ▲ read 300,000 · kept 14,127 · 18.9 ms
```

- **Lines of the SQL** say what the database did there: rows, time, the index it used. `▲` marks what stands out. The text of the
  file never changes. Edit the statement and its lines go away; undo the edit and they come back.
- **What stands out** is above the steps, at most four lines: a step that took a fifth of the time or more, a table read to keep
  few of its rows, a subquery run again for each row, a sort or join that did not fit in memory, and rows expected five times
  off. They are measured facts, not advice. Choose a line to go to its step.
- **Each step** has its share of the time, rows, the rows expected, the rows read and how often it ran. Steps that took no
  time worth naming are folded into the one above; `m` shows every step.
- **Move over the steps** and each one's place in the SQL lights up; `g` goes there. Move the caret in the SQL and its
  step is selected.
- `n` takes the lines off the SQL and puts them back. `t` shows the database's own text.

**Run and Explain refuses every statement that writes**, also when writes are allowed, since it would carry out the change. Use
Explain Plan for those. A step whose place cannot be known for certain is not marked, and the tab says so.

| Database | Explain Plan | Run and Explain |
| --- | --- | --- |
| PostgreSQL, DuckDB | steps with the rows expected | yes |
| Redshift | steps with the rows expected | no |
| SQLite | steps, without numbers | no |

### Pivot tables

`p` in the results, or the table icon among the kinds, turns the rows into totals: say countries down, order states across, and
the sum of the orders in each cell. Lenz proposes one, and the side bar changes it:

- **Rows** goes down the side, with **Inside** and **Inside 2** as further steps within each line; **Columns** goes across. Dates take
  **By** in both. Tick up to four Y columns, each with its own Sum, Average, Count, Count Distinct, Min or Max; with none
  ticked the cells count the rows. A ticked column is skipped by the other settings until you untick it.
- **Show** gives each number as it is, or as a part of its line, its column or everything.
- **Click a heading** (`s` on a cell) to sort by it, again to turn the order round. **Click the sign before a name** (Space) to close
  or open the lines inside it. **Shade** colors the cells by their size. **Totals** takes the totals away.
- **Copy** and **Export** give the pivot itself: a column for each step down the side, so it goes into a spreadsheet as it is. The
  export also offers the pivot with its totals, or the fetched rows.

A total is counted from the rows, not from the cells, so an average or a distinct count is right there too. An empty cell had no
rows, which is not the same as 0. Click a cell or a name and **Show These Rows** shows what is behind it. The first 100 columns and
50,000 lines are drawn: the smallest columns after them become **Other**, and the line under the pivot counts the lines left
out. A saved pivot goes on a dashboard, where a click on a cell, a name or a heading filters the other charts.

**Colors.** A chart takes the theme's colors, or one of five palettes: Vivid, Color-Blind Safe, Warm, Cool and Muted. Click the
palette's name in the side bar, or choose **Chart Colors…**, for the list; under the palettes it has each series, bar column
or slice, and there you give one a color of its own: a name such as red, or any color as `#0a66c2`. A click on a series' name
in the side bar goes straight to it. Each palette has a set for light themes and one for dark.

**Save Chart…** keeps the shown chart with its query as an SQL file, listed under the connection's **Charts** in the Database
panel. Two comment lines above the query hold its title and settings, so the file runs in any SQL tool:

```sql
-- chart: Revenue by country
-- area, x placed_at by month, y sum total, series country, stacked, colors warm, color Greece red
select placed_at, country, total from orders;
```

Opening it from the panel reads the rows and draws the chart; where the file may write, you run it yourself. Changing the
chart rewrites its line in the open file, which Undo takes back. When a column is gone, the table shows and says so.

**Export Result…**, or the heading's **Export** button, writes CSV,
TSV, JSON, JSON Lines, Markdown, HTML, SQL INSERT statements or Excel (XLSX), either the fetched rows or the whole
result read again; **Copy As…** copies the selected values in the same text formats. **Fetch All** (`A`) and **Count
Rows** (`#`) read the rest of a result or count it. The value viewer (`v`) shows a value as text, indented JSON or
hexadecimal (Tab switches).

**Query History** keeps each connection's last 1,000 runs, without their values, and lists each statement once with its
newest run and how often it ran; **Save as Snippet…** and
**Snippets…** keep named SQL for every connection. **Format SQL** lays out the statement at the caret. A statement with bind parameters (`?`, `$1`, `:name`, `@name`) asks for their values
before it runs.

## Dashboards

A dashboard shows saved charts on one page, read together. Its charts may come from different connections, so
dashboards stand beside the connections in the Database panel, under **Dashboards**, and Search Everywhere finds them
by name. **New Dashboard…** (F7) makes one, **Add Chart…** adds a saved chart, and **Add to Dashboard…** on a chart in
the Database panel does the same from there.

- **Point at a date** in one chart and it is marked in every chart; where they group by different periods, the period that
  holds it. A place set to show **figures** gives that period's numbers and their change from the one before.
- **Click a bar, slice, series or period** and every other chart with a column of that name shows those rows alone. It uses
  the rows already read and runs no SQL. What is filtered stands beside the title, each with a ×; Escape takes the last
  away. A chart that has no such column says that it is not filtered.
- **Parameters**: write `:country` in a chart's SQL and the dashboard asks for it, for all charts that name it. `:from` and
  `:to` come from one **period**, such as Last 30 Days or two dates. A value goes in as a quoted literal, never as SQL.
- **Each chart** opens over the whole page (Enter), shows its rows (`r`) or its query (`o`).
- **Refresh Dashboard** (F5) reads again, and **Refresh Every…** does it each 1, 5, 15 or 60 minutes while the dashboard is
  in front. The old chart stays until the new one is there, and one that fails says why.
- **Dashboard Colors…** (`c`) chooses the palette for all charts and a color by name: Greece keeps its color in each of them.
  In Edit Layout `c` changes one chart alone.

**Edit Layout** (`e`) moves a chart by dragging it and sizes it by its edges, or with Shift+arrows, `+`, `-`, `>` and `<`. A
chart stands beside the one before, below it, or on a new row, and shows as a chart, a table or figures.

The page is a small TOML file in `$XDG_DATA_HOME/lenz-sql/dashboards/`, and **Code** beside its title (`t`, or
**Show / Hide Dashboard Code** in F7) shows it. In a split view the page and its code stand side by side, each in its
own pane. Every change to the layout is an edit of that text, so Undo and Save work as in any file. A `.toml` file with a
`[lenz-dashboard]` table opens as a page from any folder, so a team can keep one with its charts in a repository.
There each chart needs `connection = "…"`, the connection's name on your machine.

```toml
[lenz-dashboard]
title = "Shop sales"
colors = "warm"
color = { Greece = "red" }

[[chart]]
file = "../consoles/shop/charts/Revenue by country.sql"
width = 8     # of 12
height = 14   # lines of text

[[chart]]
file = "../consoles/shop/charts/Orders.sql"
place = "below"   # or "row"; beside the one before without it
show = "figures"  # or "table"

[[parameter]]
name = "period"
kind = "period"   # or text, number, date, list
value = "This Year"
```

A dashboard reads on sessions of its own that cannot write, also while Allow Writes is on. It asks before the first reading
on a Production connection, and for a dashboard from outside Lenz SQL's own folder. Nothing it reads is written to disk.

## Work with an agent

Claude Code or pi can answer questions about your data in Lenz SQL. [AI features](ai.md) says what you need and how to start
one; in Lenz SQL the setting is its own and is off until you turn it on.

| You ask | You get |
|---|---|
| "how did revenue develop by country this year?" | A chart or table beside its SQL in `agent.sql`, with what the agent assumed in the line above |
| "why the jump in March?", after **Ask Agent About This** | An answer from queries it runs itself |
| "keep this chart" | A saved chart, under Charts |
| "make a dashboard of shop sales" | A dashboard of saved charts, as a change you save or undo |

- **What it reaches.** The connection you work on, and those you add with **Agent Connections…** or a click on `Agent: …` in
  the status bar.
- **What it sees.** Schemas, and the rows of its queries. Rows are kept from it on a connection tagged Production until you
  allow them, and on any other when you turn off **Agent Sees Rows** (in the connection's form or its row menu). It can still
  show you a chart that it cannot read itself. What it reads may go to a model in the cloud.
- **What it can do.** Read. Its queries run in a read-only session of their own, one at a time, for 45 seconds at most; the
  status bar shows the one that runs, **Stop Agent Query** stops it, and Query History lists them. It never replaces a chart
  of yours, and it hears of your changes to a dashboard before it can change it again.
- **Ask Agent About This** (Alt+Shift+A) sends along what you point at with your next prompt: the statement at the caret, a
  failed one with its error, selected values, a chart with its marked part, or a table in the panel. The status bar names it,
  and a click there takes it back.
- **About This Answer** lists the assumptions, the SQL and the queries that came before it.
- **DuckDB files.** Its queries read other files only in folders you allowed. When it asks for one, **Allow This Folder** adds
  it; the connection's form lists them.

While you work elsewhere in Lenz SQL an answer waits in the status bar and takes nothing over.

## Table views and editing

**Open Table** (F4, or a double click in the panel) opens a table or view in a file of its own under the
connection's `.tables` folder, holding `SELECT * FROM table;`, and runs it; edit its SQL to narrow or order it. A
header click sorts on the server while rows remain to fetch.

A result of one table's own columns, when the table has a primary key the result shows, edits its rows: Enter or F2
types in a cell (Enter, Tab or an arrow keeps the value), `n` sets NULL, Delete marks rows for deletion, `u` reverts
the selection. **Insert Row** (Insert) adds a row and **Duplicate Row** (`D`) copies the cursor's one. Edits stay
marked until **Apply Edits** (Ctrl+S, or the run key in the grid) sends them by key in the connection's transaction,
which needs **Allow Writes…** first (offered where Apply goes; in the desktop app the lock beside the connection's name in the top bar changes it too); Commit or Rollback ends it. **Preview
Pending Changes** (`P`) shows the statements Apply would send. **Go to Referenced Row**
(`g`) follows a foreign key to the row it references.

Drag the line above the results heading (the heading itself in the terminal) to make the pane taller or shorter, and
double-click it to reset; F7 has **Taller Results Pane**, **Shorter Results Pane** and **Reset Results Pane Height**
for the keys. The chart's side bar resizes from its left edge, and **Show / Hide Chart Side Bar** gives the chart the
whole pane. The window's icons come from a small font Lenz embeds, so no Nerd Font is needed; the terminal uses the
font of your terminal and shows plain marks when Lenz Code's File Icons setting is off.

## Writing

Read-only is enforced by the database, not by guessing at SQL: SQLite and DuckDB open their files read-only, and
PostgreSQL and Redshift run each statement in a `READ ONLY` transaction. **Allow Writes…** (F7) reopens the
connection writable until reconnect or restart; statements then run in one transaction until **Commit** or
**Rollback** (while it is open, that connection cannot be edited or deleted; the others can), unless the connection's **Transactions** is set to auto, which commits each run, Apply and import. A
connection tagged **Production** in its form shows in the error colour, Allow Writes on it asks you to type its name,
and statements that may write, Apply and an import ask before they run. A connection's **Colour** marks its panel
row and its results. **Import CSV…** loads a CSV or TSV file into a table, or a new one, once writes are allowed.

A server connection can go through an **SSH tunnel**: give the SSH host (and user, port or key file) in its form.
Lenz SQL runs your system's `ssh` with your keys or agent; it never asks for or keeps an SSH password.

## Comparing schemas

**Compare Schemas…** (F7) reads two connections, or a connection and a folder of `.sql` files, writes each object as
normalized DDL, and opens Lenz Diff on the two folders.

## Limits

- Redshift has not been tried on a live cluster, and IAM sign-in is not supported.
- Windows: `secrets.toml` is not limited to your user, the keyring and DuckDB's Stop have not been run there, and
  the `duckdb` CLI may show a console window. See [Windows](windows.md).
- Query plans were tried on PostgreSQL 16, DuckDB 2.0 and SQLite. Redshift's are read from its documented form only.
- Native macOS is unverified. DuckDB's Object Details and editing, and SSH tunnels to a live bastion, have not been
  tried; PostgreSQL's were tried on a local PostgreSQL 16.
- An agent was tried on a local PostgreSQL 16, not on Redshift; with Claude Code and pi themselves only by a stand-in that
  speaks as they do.
- The terminal reports Ctrl+Enter only where the terminal sends modified keys, and some terminals do not send
  Shift+F9; F9 and the F7 menu always work. Charts in the terminal are braille lines and half-block bars and pies.

The [terminal guide](tui.md) has the full reference: every command, key, refusal and gap in both adapters.
