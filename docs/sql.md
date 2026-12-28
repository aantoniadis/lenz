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

**Schema Diagram** (F7) draws the connection's tables with their columns and a line for each foreign key (in the
terminal, each reference names what it references); a double click or Enter opens a table. **Sessions…** lists a
PostgreSQL server's sessions, to cancel a query (Enter) or end a session (Delete). **Compare Data…** compares the
selected table's rows with the same table on another connection in Lenz Diff.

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

There are eleven kinds, by their icons in the side bar (**Chart Kind…** in the F7 menu lists them with what each is for):

| Kind | Draws |
| --- | --- |
| Bar, Horizontal Bar | A bar for each category; the second has room for long names and scrolls. **Stack** puts a series column's values side by side, on each other, or as parts of 100% |
| Line, Area | Change over dates or numbers; an area stacks its series |
| Bar and Line | Two Y columns, each on an axis of its own: the first as bars, the second as a line |
| Pie, Donut | The parts of a whole, largest first; the donut has the total in its middle. Past seven, the smallest are **Other** |
| Heatmap | A shade for each pair of the X and series columns' values; scrolls when its lines do not fit |
| Number | One value; with dates on X and a **By**, the last period and its change from the one before |
| Scatter, Histogram | Points without lines; how often values occur |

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

**Export Result…**, or the heading's **Export** button, writes CSV,
TSV, JSON, JSON Lines, Markdown, HTML, SQL INSERT statements or Excel (XLSX), either the fetched rows or the whole
result read again; **Copy As…** copies the selected values in the same text formats. **Fetch All** (`A`) and **Count
Rows** (`#`) read the rest of a result or count it. The value viewer (`v`) shows a value as text, indented JSON or
hexadecimal (Tab switches).

**Query History** keeps each connection's last 1,000 runs, without their values, and lists each statement once with its
newest run and how often it ran; **Save as Snippet…** and
**Snippets…** keep named SQL for every connection. **Format SQL** lays out the statement at the caret, and **Explain
Plan** shows its query plan. A statement with bind parameters (`?`, `$1`, `:name`, `@name`) asks for their values
before it runs.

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
- Native macOS is unverified. DuckDB's Object Details and editing, and SSH tunnels to a live bastion, have not been
  tried; PostgreSQL's were tried on a local PostgreSQL 16.
- The terminal reports Ctrl+Enter only where the terminal sends modified keys, and some terminals do not send
  Shift+F9; F9 and the F7 menu always work. Charts in the terminal are braille lines and half-block bars and pies.

The [terminal guide](tui.md) has the full reference: every command, key, refusal and gap in both adapters.
