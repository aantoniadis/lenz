# Lenz SQL

Lenz SQL is a database console in the Lenz family: SQL files in Lenz Code's editor, run against a connection, with
the results in a pane under the editor. It has a desktop window (`lenz sql`, installed as `lenz-sql`) and a terminal
app (`lenz sql --tui`, `lenz-sql-tui`) over the same core, so every command below works in both; where keys or
looks differ, the [terminal guide](tui.md) says so and lists every detail and limit.

It reads SQLite files, DuckDB files through your own `duckdb` CLI, PostgreSQL servers, and Redshift clusters (built
from AWS's documentation and **untested against a live cluster**). Every connection opens read-only.

## First steps

1. Start it with `lenz sql`, or `lenz sql path/to/file.sql` to open a file.
2. Press F7 and choose **Add Connection…**. Pick a kind with Left/Right, fill in its fields (Tab moves between
   them), press **Test**, then **Save**. The connection appears in the **Database panel** on the right with an empty
   `console.sql`.
3. Type a statement in the console and press Ctrl+Enter (F9 in the terminal) to run the statement at the caret, or
   Ctrl+Shift+Enter (Shift+F9) to run the whole file. Stop is Ctrl+F2.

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

To change a connection, right-click its row (or press Shift+F10 on it) for its menu: **Edit Connection…**, **New
Console**, **Refresh Schema**, **Allow Writes…**, **Read-Only** and **Delete Connection…**. The pencil at the end of
a connection's row (under the pointer, or on the selected row) and F2 open its form directly.

## Running and results

Each statement gets a **run gutter** control on its first line: ▶ runs that statement alone, and after a run the
control shows its outcome (✓ done, ✗ failed, ○ stopped or skipped); clicking an outcome shows its result.

The **results pane** keeps a tab per statement of the last run: a table fetched 500 rows at a time (Fetch More, or
moving past the last row), bounded at 200,000 rows or 64 MiB, with view-only sort and filter and a value viewer.
NULL is dimmed and distinct from empty text. Exact numbers (PostgreSQL `numeric`, DuckDB `DECIMAL`, integers past
64 bits) keep the digits the database printed when shown, copied and exported, and sort and chart by their value.
Select values by click, drag or Shift+arrows and copy them as
tab-separated text with Ctrl+C (with column names: Ctrl+Shift+C, `Y` in the terminal). The heading's **Table |
Chart** toggle (or `c`) shows the fetched rows as a bar, line, scatter or histogram chart, guessed from the columns
the first time; a side bar beside it changes the kind, X, series and Y columns, each change drawn at once, and the
Y columns are listed in their series' colours. Dates on the X axis may carry a UTC offset, as `timestamptz` prints
them; over text categories a chart draws the first 1,000 and says how many it leaves out. **Export Result…**, or the heading's **CSV** button with CSV chosen,
writes CSV, TSV, JSON or JSON Lines, either the fetched rows or the whole result read again. **Query History** keeps each connection's last 1,000
statements, without their values.

Drag the line above the results heading (the heading itself in the terminal) to make the pane taller or shorter, and
double-click it to reset; F7 has **Taller Results Pane**, **Shorter Results Pane** and **Reset Results Pane Height**
for the keys. The chart's side bar resizes from its left edge, and **Show / Hide Chart Side Bar** gives the chart the
whole pane. The window's icons come from a small font Lenz embeds, so no Nerd Font is needed; the terminal uses the
font of your terminal and shows plain marks when Lenz Code's File Icons setting is off.

## Writing

Read-only is enforced by the database, not by guessing at SQL: SQLite and DuckDB open their files read-only, and
PostgreSQL and Redshift run each statement in a `READ ONLY` transaction. **Allow Writes…** (F7) reopens the
connection writable until reconnect or restart; statements then run in one transaction until **Commit** or
**Rollback**. While it is open, that connection cannot be edited or deleted; the others can. A connection tagged **Production** in its form shows in the error colour, and Allow Writes on it asks
you to type its name.

## Comparing schemas

**Compare Schemas…** (F7) reads two connections, or a connection and a folder of `.sql` files, writes each object as
normalized DDL, and opens Lenz Diff on the two folders.

## Limits

- Redshift has not been tried on a live cluster, and IAM sign-in is not supported.
- Windows: `secrets.toml` is not limited to your user, the keyring and DuckDB's Stop have not been run there, and
  the `duckdb` CLI may show a console window. See [Windows](windows.md).
- Native macOS is unverified.
- The terminal reports Ctrl+Enter only where the terminal sends modified keys, and some terminals do not send
  Shift+F9; F9 and the F7 menu always work. Charts in the terminal are braille lines and half-block bars.

The [terminal guide](tui.md) has the full reference: every command, key, refusal and gap in both adapters.
