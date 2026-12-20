# Terminal frontend

For the code reader, see the [terminal editor guide](code/tui.md).

**Lenz SQL** (`lenz sql --tui [FILE.sql]`, installed as `lenz-sql-tui`; start with the [Lenz SQL guide](sql.md)). Both adapters run
the same `crates/sql-core` over SQLite, DuckDB, PostgreSQL and Redshift connections listed in `connections.toml` (opened
read-only until **Allow Writes…**),
inside Lenz Code's whole view:

- **Add Connection…**, **Edit Connection…** and **Delete Connection…** (F7) keep `connections.toml`
  (`$XDG_CONFIG_HOME/lenz-sql/`) without hand editing. The form picks a kind (SQLite, DuckDB, PostgreSQL,
  Redshift; Left/Right or a click), then its fields: Tab and Shift+Tab (or Down and Up) move between those that are
  enabled, Enter saves (or tests, or cancels, on that button), Escape cancels, Ctrl+V in the GUI and a terminal's
  paste insert text. A PostgreSQL or Redshift form takes host, port, database, user, where the password lives (**keyring**, the
  OS keyring under service `lenz-sql`; **plaintext**, `secrets.toml` beside the list, written readable by the user
  only, with a warning under the choice; **none**, not for Redshift), the password (shown as dots, empty on Edit to keep the stored
  one) and TLS (**verify-full**, the default, with an optional CA file; **require**, encrypted without checking the
  certificate; **disable**) and an optional **SSH tunnel** (host, user, port 22 by default, key file: the system's
  `ssh` forwards a free local port with `BatchMode`, so only your keys or agent sign in, never a typed password; TLS
  still checks the server's own name). Its **Database** field lists the server's databases (F4 or Alt+Down, or the
  ▾ beside it in the GUI) after signing in as Test does, to `postgres` (Redshift: `dev`) while the field is empty.
  Every kind has **Production** (no/yes): yes is written as `production = true` and tags the connection (below);
  **Colour** (none, red, orange, yellow, green, blue, purple; `color = …`) draws the connection's panel row, and the
  results heading (a stripe in the GUI, its name in the terminal), in that colour; **Transactions** (manual or auto;
  `auto_commit = true`) commits each run, Apply and import at its end once writes are allowed. The form is in parts
  under headings (Connection, Sign-in, Encryption, SSH tunnel, Safety, Consoles folder): the GUI shows the kinds as
  cards with a badge and what each reaches, the terminal the kind's line with the same words. Fields with choices step with Left/Right/Space, or a click on the focused field in the
  GUI, and take no typing. Passwords never go into the list, a notice or the history; Delete removes the stored one.
  `statement_timeout` (for example `"30s"`; milliseconds on Redshift) is a list key only. Read-only, each PostgreSQL statement runs alone in
  its own `READ ONLY` transaction, paged through a cursor, and `COPY … TO` is refused before it is sent; Stop sends the server's
  cancel request. One result keeps its cursor open per connection: running another statement ends it, and fetching
  more of the earlier one then says so. **Redshift is untested**: it is built from AWS's documentation without a
  cluster to try it on, through the PostgreSQL driver (port 5439, verify-full by default), so please report what you
  find. Each statement runs in its own `READ ONLY` transaction; Redshift has no savepoints, so a query (by its first
  word, `SELECT` or `WITH`) pages through a cursor and anything else runs as itself, Refresh Schema and Compare end
  an open result's cursor first, and reads wait for a write transaction's Commit or Rollback. `UNLOAD` is refused
  read-only like `COPY … TO`. The schema comes from `SVV_ALL_TABLES`, `SVV_ALL_COLUMNS` and `SVV_REDSHIFT_FUNCTIONS`.
  When Stop's cancel requests have not ended a query after 2 s, a second session ends the first with
  `PG_TERMINATE_BACKEND` and Lenz SQL connects again; the notice says the session restarted. IAM credentials are not
  supported yet. DuckDB runs through the user's own `duckdb` CLI (on `PATH`, or the editor
  settings' `duckdb_executable`; without one the connection says how to set it): one process per connection, with
  `-readonly` until Allow Writes, so settings, attachments and temporary tables carry between statements, and column types come from
  `DESCRIBE`. Read-only, `COPY … TO` and `EXPORT DATABASE` are refused; dot commands, a second statement and an unterminated string or comment
  are refused before they are sent. Stop interrupts the query; the CLI then exits, so its session starts again and
  the notice says that temporary tables, settings and the open transaction were discarded. Booleans show and export
  as `true`/`false` on DuckDB and PostgreSQL. Save refuses an empty name or path, a name or folder another
  connection has, an id with `/ \ : * ? " < > |` or a leading dot, and a path with no file, each beside its field,
  and then leaves the file as it was. **Test** opens the database read-only once and says how many tables and views
  it has. Writes keep the list's comments, order and other keys (a deleted connection takes the comment lines right above its
  header), and replace it in one step; a new connection's
  folder and `console.sql` appear at once. Edit keeps the id, so a rename writes it and the consoles stay. Delete asks
  whether to keep the consoles folder or move it to the trash (Linux only, once its consoles are closed). A list
  with an error, or with connections as an inline array, is refused until it is fixed by hand.
- The **Database panel** on the right, in place of Lenz Code's explorer, leaves Lenz Code's menu and Back/Forward at
  the window's top left; its edge is its left side (a line in the terminal). It holds a node per connection with its
  kind's mark: the GUI draws the database's logo, and the terminal, which cannot draw it, its letter in the brand's
  colour (S SQLite, D DuckDB, P PostgreSQL, R Redshift); `!` follows a connection with a problem. Other rows get a
  codicon in a theme colour: the Consoles folder and its files, Schema, a PostgreSQL schema (muted), a table (accent),
  a view, and a column by its type's family (number, text, date/time, boolean, structured, binary, other) in that
  literal's syntax colour; a column's type is dimmed at the row's end, shortened to the room its name leaves, and
  the filter matches the name only. The GUI draws codicons from the Lenz Icons font it embeds, so they show whatever
  fonts are installed; the terminal draws them in its own font, as Lenz Code's tree does, and follows Lenz Code's
  File Icons setting (and `LENZ_ICONS=plain`): off, it shows the tree's plain marks. Its **Consoles** are
  the `.sql` files of the connection's folder in `$XDG_DATA_HOME/lenz-sql/consoles/` (one folder per connection,
  named by its `id`, or its name when the list gives none, starting with an empty `console.sql`; Lenz SQL never
  writes into an existing folder); activating one opens it in Lenz Code's view, and **New Console** (F7) adds
  `console 2.sql` and so on. Its **Schema** lists tables and views with their columns and types (on PostgreSQL,
  under their schema), read on the
  connection's worker when first expanded and again on **Refresh Schema** (F7); a reply to an earlier read is
  dropped. A column of a described table notes its place in the primary key ("PK · INTEGER") or what it references
  ("→ customers · INTEGER"). Alt+1 shows the panel with the keys, or hides it when it has them (also the pane's
  **Panel** button and the × in the panel's title); hidden, it gives Lenz Code's view the width. The title's buttons
  are Refresh Schema, **Collapse All** (every node but the connections), the filter, Add Connection and hide, each
  dimmed while it cannot run; a narrow panel keeps the last three (the terminal draws ↻ ⊟ / + ×). Keys
  in it: arrows, Home/End, Page Up/Down, Left/Right to collapse or expand, Enter to activate, typing to filter,
  Esc back to the editor. **Select Opened Console** reveals the active console. A click on a chevron
  expands, on a node or console activates; the wheel scrolls it and its edge drags its width. With no connections it
  offers **Add Connection…**. Edit and Delete Connection act on the panel's selected connection while it has the
  keys. A connection's row has a menu (right-click, or Shift+F10 on it; also the Menu key, in a terminal only where it
  reports that key): Edit Connection…, New Console, Refresh Schema, **Choose Schemas…** (a server's: checkboxes,
  Space or Enter toggling one, "All schemas" all of them; hidden schemas leave the tree, kept in `panel.json`, and the
  Schema row says "2 of 5 schemas"), Allow Writes…, Read-Only, Delete Connection… and Import CSV as New Table…, each
  on that row's connection; a table's row adds Open Table, Object Details, Generate SELECT / INSERT / UPDATE / DELETE /
  DDL and Import CSV… first (a view's, Open Table, Object Details, Generate SELECT and DDL), refused
  rows with their reasons (the terminal dims them; the reason is the notice once picked). The GUI opens it at the
  pointer and the terminal at the clicked cell, both inside the window; from a key, under the row. Its pencil mark
  (under the pointer, or on the selected row) and F2 open the connection's form without the chooser; F2 rather than
  a letter, because typing in the panel starts its filter. The filter (typing, Ctrl+F, or the title's magnifier, `/`
  in the terminal) shows only the rows whose names match, from the schemas read so far, with their nodes; Up/Down
  move, Enter ends it on the row in the whole tree, Esc or × clears it. Both adapters draw it as a field under the
  title; the window's magnifier and field have a tooltip, the terminal's field a placeholder. Its shown state, width and expanded nodes are kept in `$XDG_STATE_HOME/lenz-sql/panel.json`, and an
  expanded schema is read again at start. A file's connection is its folder. Any other `.sql` file asks once for a connection when it
  becomes active (or with **Choose Connection…**); the choice is kept in `$XDG_STATE_HOME/lenz-sql/files.json`.
  Files are edited, saved and closed by Lenz Code itself, with its completion from the connection's catalog.
- **Run Statement** (Ctrl+Enter in the GUI, F9 in the terminal) runs the selection, split into statements, or the
  statement at the caret (between statements, the one before it); when the caret is inside a CTE or a subquery of
  that statement, a list offers the whole statement, the CTE (by its name) or the subquery, outermost first (the run
  key again, or Enter, runs the choice; an edit of the file since makes it stale); a statement with **bind parameters**
  (`?`, `?1`, `$1`, `$name`, `:name`, `@name`, found by the dialect's tokenizer, so none in strings, comments or
  dollar-quoted bodies; PostgreSQL's `?` is its JSON operator) asks for their values first, typed as SQL (`42`,
  `'text'`, `NULL`) and offered again next time; the statement runs with them in its text, as its tab and history
  show it. Statements that may write on a **Production** connection allowing writes ask before they run. **Run File** (Ctrl+Shift+Enter, Shift+F9) runs
  every statement top to bottom and stops at the first error; **Stop** (Ctrl+F2) ends the running statement and
  skips the rest, or ends a Fetch More (the pages before it stay). Lenz Code's status bar shows the connection, or
  the statement and time while one runs, and the running statement is marked in the editor until it ends or the
  file is edited.
- The run gutter, in Lenz Code's test-run column of each open `.sql` file, puts a control on each statement's first
  line: ▶ until it ran, then its last run's outcome as the results tabs show it (● running, ✓ done, ✗ failed, ○
  stopped or skipped; pointing at it in the GUI says which). Clicking ▶ runs that statement alone without moving the
  caret (refused, with the reason, while a run is in progress); clicking an outcome shows its result tab. Marks move
  with lines added above; an edit inside a statement returns it to ▶. A file without statements has no column.
- The results pane under the editor shows the active file's last run: a strip of tabs, one per statement, the shown
  one marked (the GUI lights it in the window's background with an accent bar; each tab names its outcome and its
  table for a table's rows, else its statement cut short, the statement in full under the pointer; a failed one in
  the error colour). **Close Result** drops a tab, closing its cursor: its × (on the shown tab, and in the GUI on
  another under the pointer). With no connection yet, the empty pane offers an **Add Connection…** button. And a
  toolbar (GUI: raised buttons with icons from the embedded Lenz Icons font,
  so no Nerd Font is needed, words dropped in a narrow pane, each naming its command, key or reason under the pointer;
  terminal: the heading's marks and words): Run, Run File, Stop, Table | Chart, Filter, Export, Apply (while the
  result's connection is read-only, **Allow Writes…** in its place), Preview and Discard while edits wait, then
  Maximize, the Panel and the command menu. **Maximize / Restore Results** (F7, or the toolbar's button) gives the
  pane all the room Lenz Code's view leaves it and back; a drag, a step or a reset ends it. Each result is a table (names with
  dimmed types, row numbers, column lines; GUI columns resize by their header's edge) of 500-row pages (Fetch More, or moving past the last row), bounded at 200,000 rows or 64 MiB with a notice;
  view-only sort and filter; NULL dimmed and distinct from empty text; a header marks a primary-key column (a key in the
  GUI, `PK` in the terminal), a reference (a link, `FK`; its table under the pointer in the GUI), a column filter (a
  funnel, `▿`) and a computed column (its name in italics); a value viewer (`v`, Enter on a result that
  does not edit, the cell's text, its JSON indented, or its bytes in hexadecimal with their text: Tab steps,
  `c` copies, `e` types a new value; JSON highlighted in the theme's syntax colours); statement and fetch times; **Fetch All** (`A`, or the summary's button in the
  GUI) fetches every page up to the bound and **Count Rows** (`#`, or its button) counts the whole result, the summary
  then saying "500+ of 12,345 rows". Results stay until their file closes; closing a file while it runs stops the run. Its top edge drags its
  height: in the GUI a handle on the line over its heading (a resize pointer, lit under the pointer), in the terminal
  the heading row itself (lit under the pointer, with a hint; a drag from a tab shows it and drags too); a double
  click there resets it. **Taller Results Pane**, **Shorter Results Pane** (tenths of the room) and **Reset Results
  Pane Height** in F7 do it from the keys; they have no shortcut, as Lenz Code's view uses Ctrl/Alt/Shift+Up/Down.
  The height is a share of the room, kept per window for the session (not saved), and clamped at every size so the
  pane keeps three lines and Lenz Code's view its tabs, status and a few lines, as far as the room allows. Running in Lenz Code's
preview tab keeps the tab, so the next file opened does not replace it. A filter matches
  values' shown text, never NULL. **Query History** keeps 1,000 statements per connection, newest first, with
  when, how long, rows and outcome, and no result values; typing filters it, and choosing one inserts it at the
  caret. **Save as Snippet…** keeps the selection or the statement at the caret under a name, for every connection,
  in `$XDG_CONFIG_HOME/lenz-sql/snippets.json`; **Snippets…** lists them (typing narrows by name or text), Enter
  inserts one at the caret and Delete removes the selected one while the filter is empty. **Format SQL** rewrites the
  selection or the statement at the caret (clauses on their own lines, a SELECT's columns one a line, AND/OR in
  conditions, subqueries indented, SQL's words in capitals; strings, quoted names and comments as they were) as one
  undoable edit. **Explain Plan** shows the plan of the selection or the statement at the caret: SQLite's EXPLAIN
  QUERY PLAN as a tree, the servers' and DuckDB's text as given. The editor completes table names after FROM and
  columns, qualified or not, from the connection's schema.
- Selection and copy: a click selects a value, Shift+click, Shift+arrows or a drag a rectangle, a row number its
  row, Ctrl+A every fetched value; the wheel scrolls without changing it, and sorting or filtering narrows it to the
  cursor's value. A selection of more than one value adds to the summary how many it holds and, of its numbers, their
  sum, mean, least and greatest ("12 selected · Σ 340 · avg 28.3 · min 1 · max 99"); past 250,000 values, only how
  many. Ctrl+C copies it tab-separated (NULL empty, fields with tabs, line breaks or quotes quoted);
  **Copy with Headers** (Ctrl+Shift+C in the GUI, `Y` in the terminal, both in F7) adds the column names; `y`
  copies in the terminal too, through OSC 52. **Copy As…** (F7) copies it as CSV, TSV, JSON, JSON Lines, Markdown,
  HTML or SQL INSERT (named for the result's table when it has one).
- Column filters: **Filter by This Value** (`=`) keeps the rows whose cursor column shows exactly the cursor's value
  (NULL: the NULLs); **Filter This Column…** (`F`) asks for text the column must hold (case ignored), `=text` for
  exactly it or `NULL`; each column keeps one, together with the result's filter, and **Clear Column Filters** drops
  them. The summary says how many rows they show; rows to insert stay in view whatever they hold.
- The grid's menu (a right-click on a value, which selects it unless the selection holds it; Shift+F10 or the Menu
  key under the cursor): Copy, Copy with Headers, Copy As…, View Value, Filter by This Value, Filter This Column…,
  Clear Column Filters, Edit Value, Set to NULL, Insert Row, Duplicate Row, Delete Rows, Revert Selected Edits, Go to
  Referenced Row and Export Result…, each with its key in the grid, a row that cannot run dimmed with its reason.
- Charts: the results heading's **Table | Chart** toggle (**Show Chart** and **Show Table** in F7, `c` in the grid)
  draws the fetched rows in the grid's view as a chart in place of the table, with no dialog: the first time with a
  kind, X and Y columns guessed from them, after that as it was left; the table returns scrolled as it was. A result
  without a number column has its Chart segment dimmed, and a click says why. A side bar to the chart's right (above
  it in a narrow pane; none in a tiny one) changes it; its left edge drags its width (a double click on it in the GUI
  resets it), clamped so the bar keeps 20 columns and the chart 36, and **Show / Hide Chart Side Bar** (F7) gives the
  chart the pane's width or the bar back, each change drawn at once: the kind, X and Series pickers
  (‹ steps back, the name and › forward) and the Y columns, which show their series' colours as the legend; the X
  column and a column that is not numeric are dimmed and refused as Y with their reason. **Edit Chart…** (F7, or
  Enter on the chart) lists the same settings for the keys, changed with Left/Right or Enter (Space in the terminal
  toggles a Y) and drawn at once behind the list; Done or Escape closes it. Under the chart "plotted N rows", or
  under the pointer its nearest X and values. The GUI paints round 1-2-5 ticks over faint rules, every category label
  that fits (else shortened), the axes' column names, bars with gaps and rounded ends, and a crosshair with a box of
  the values under the pointer; the terminal draws braille lines and points and half-block bars on the same ticks,
  with every category label that fits and a column marking the pointer. Over text categories a chart draws the
  first 1,000 and its summary counts the rest. Exact numbers (PostgreSQL `numeric`, DuckDB `DECIMAL`, integers past
  64 bits) chart and sort by value and keep the server's digits in the grid, copies and exports (JSON writes them
  as strings); dates on the X axis may carry a UTC offset and are placed in UTC.
- Export: **Export Result…** (F7, `e` in the grid, or the toolbar's **Export** button; CSV and its path chosen, so
  Enter saves) writes CSV (RFC 4180), TSV, JSON (an array of objects, numbers, booleans and NULL typed; exact numbers as
  strings, so no digit is lost), JSON
  Lines, Markdown (a pipe table), HTML (a standalone page), SQL INSERT statements (named for the file) or Excel
  (XLSX, streamed: a bold, frozen header row, numbers as numbers, at most 1,048,575 rows and 32,767 characters a
  cell). The file path is typed in the dialog (`~/` is the home folder; the home folder is
  offered first), Left/Right change the format and rows; an existing file is replaced only after a second Export.
  The fetched rows (in the view's order) are written at once; **Whole result** runs a plain read (SELECT, VALUES,
  SHOW, EXPLAIN without ANALYZE) again on the connection and streams every row, past the 200,000-row bound, Stop
  ending it with no file written. PostgreSQL reads it through a cursor of its own in a `READ ONLY` transaction (a
  savepoint when a result's cursor is open, which stays; Redshift ends that cursor first and waits for a write
  transaction's end), and Stop sends the server's cancel request; DuckDB runs
  it in the connection's CLI after reading the open result to its end. All write a
  temporary file beside the target and rename it once complete.
- Writes: **Allow Writes…** (F7) reopens the active file's connection writable; it is off again on reconnect,
  on restart and when Reload Connections finds the connection changed. A SQLite or DuckDB file must exist (none is made). The first statement then
  begins an explicit transaction that stays open until **Commit** or **Rollback** (F7, and buttons in a row above the
  result tabs in the GUI, in a bar on the bottom row in the terminal, shown whatever file is active while it is
  open, Rollback kept in a narrow window); other
  programs see the changes only after Commit. Transaction control (`BEGIN`, `COMMIT`, `ROLLBACK`, `END`, `ABORT`,
  `START`, `PREPARE TRANSACTION`, but not `ROLLBACK TO` a savepoint) and `ATTACH` are refused unsent; Edit and
  Delete of that connection wait for the transaction's end (the list and the panel refuse its row; the others can be
  edited and deleted meanwhile), and the whole-result export for Read-Only. A failed statement or Stop inside it leaves
  the transaction aborted where the database does (PostgreSQL always, SQLite and DuckDB when they roll it back):
  Lenz says so, and only Rollback goes on. **Read-Only** reopens the connection read-only once no transaction is
  open: Commit or Rollback first. A **Production** connection's panel row, its console tabs and the status item show in the error
  colour, the status says "Production", and Allow Writes on it asks for the connection's name: a wrong name or Esc
  leaves it read-only; then statements that may write, Apply and an import ask before they run.
- Table views: **Open Table** (F4 in the panel, a double click on a table or view row in the GUI, a second click in
  the terminal, or its row menu) opens the table in a file of its own, `<consoles>/<connection>/.tables/<name>.sql`,
  holding `SELECT * FROM <table>;`, and runs it; the grid takes the keys. Its text is SQL like any console's: add a
  WHERE or ORDER BY and run it again. While its result has rows left to fetch, sorting by a column rewrites its
  ORDER BY and runs it again, so the order is the whole table's; once all are fetched the sort is the grid's own.
- Editing: a result of one table's own columns (`SELECT` of `*` or column names, one table without joins, no
  DISTINCT, GROUP BY, HAVING, WITH or set operation) is matched to its table once that is described, and edits its
  rows when the table has a primary key the result shows; otherwise the reason is the notice (a view, no key, the
  key left out, a computed column, binary values). Enter or F2 types in the cursor's cell (the GUI draws the field in
  it), Enter, Tab, Up or Down keep the value (Tab and the arrows then move), Esc drops it; `n` stages NULL (refused on
  a NOT NULL column), Delete marks the selected rows for deletion and unmarks them, `u` reverts the selection's edits,
  **Discard All Edits** drops them. **Insert Row** (Insert) adds a row after the fetched ones and types in its first
  cell; **Duplicate Row** (`D`) adds a copy of the cursor's row with its key left NULL to type; a NULL left in a new
  row is the table's default (its column is left out of the INSERT). A typed value takes the kind of the one it
  replaces when it reads as one; in a NULL cell, or a new row's, the kind of the column's values, else of its
  declared type. Staged values show tinted (GUI) or underlined in the strings' colour (terminal), rows to delete
  struck through in the error colour, rows to insert in the added files' colour, and the summary counts edited rows
  and rows to insert. **Preview Pending Changes** (`P`, or the toolbar's Preview) shows the statements Apply would
  send, highlighted. **Apply Edits** (Ctrl+S in the grid; the run key, Ctrl+Enter or F9, while edits wait; the
  toolbar's Apply) needs writes allowed and sends each changed row's UPDATE, then each deleted row's DELETE, by the
  primary key's fetched values, then each new row's INSERT, in the connection's transaction: Commit or Rollback ends
  it (or auto-commit does). A row the table no longer has as fetched changes nothing; its edits stay staged and the
  notice counts it. Applied values replace the fetched ones; deleted rows leave the result.
- Paged dialogs: Object Details, Explain Plan and Preview Pending Changes show their text in pages under tabs (Tab,
  Shift+Tab, Left/Right or a digit turn them, as does a click on a tab), SQL highlighted in the connection's
  dialect; the arrows, Page Up/Down, Home/End and the wheel scroll it, and the box keeps its longest page's height
  as the pages turn.
- Object Details (F3 in the panel, its row menu, or F7 on a result of one table) shows a table's or view's columns
  (type, NOT NULL, default, primary-key position, references), its keys and indexes (foreign keys, indexes, other
  constraints) and DDL, a page each: the
  database's own (SQLite, DuckDB, a PostgreSQL view's definition) or one put together from the catalog (a PostgreSQL
  table). **Go to Referenced Row** (`g`) opens the rows the cursor's foreign key references in a table view of the
  referenced table, with a WHERE on its key; Lenz Code's Back returns to the earlier file. **Generate SQL** writes a
  table's SELECT, INSERT, UPDATE (by its key), DELETE or DDL, its values as `:column` parameters, at the caret of the
  active console when it runs on that connection, else onto the clipboard.
- **Schema Diagram** (F7) reads the target connection's tables (those its panel shows, up to 60) and draws each with
  its columns, a key's marked (⚷ in the terminal) and a reference's with an arrow: the GUI as boxes laid out in rows
  on a canvas with a curve per foreign key to the column it references, the selected table's lit, the wheel
  scrolling (Shift sideways); the terminal as the tables one under another, each reference followed by what it
  references. The arrows select a table, Enter (or a double click; a single click selects) opens it as a table view.
- **Sessions…** (F7, PostgreSQL) lists the server's client sessions: user, database, state and what it waits on,
  seconds in the query and the query, this session marked and refused. Enter cancels the selected session's query
  (`pg_cancel_backend`); Delete, with the filter empty, asks, then ends it (`pg_terminate_backend`); the list reads
  again after each.
- **Compare Data…** (F7, with a table selected in the panel) picks another connection, writes the table's rows on
  both as CSV ordered by every column, and opens Lenz Diff on the two files, as Compare Schemas does.
- **Find Table or Column…** (F7) lists the tables and views of every schema read so far, and with a filter typed their
  columns too; choosing one selects it in the Database panel, expanding what leads to it (and showing a hidden
  schema).
- **Import CSV…** (a table's row menu, F7) and **Import CSV as New Table…** (a connection's) read a CSV or TSV file
  (delimiter found from its first line, or chosen; a header row or not; empty fields as NULL or empty text) a record
  at a time, quoted fields with line breaks included, and insert 200 rows a statement into the table's columns
  matched by header name (any case) or position, as text the database casts; the form names each file column's
  target before it starts. A new table gets a TEXT column per header name. Writes must be allowed; the rows go in the
  connection's transaction; Stop ends the import between statements.
- Schema compare: **Compare Schemas…** (F7) picks a left and right side with Left/Right: two connections, or a
  connection and a folder of `.sql` files (typed or pasted; `~/` is the home folder, a relative path starts there).
  Each connection's schema is read on its own worker, in a read-only transaction on PostgreSQL (a savepoint, rolled
  back, when a result's cursor is open; Redshift ends that cursor first); DuckDB's open result fetches no more rows. Stop drops the replies; the read
  itself runs to its end, except that DuckDB's reading of a huge open result's rest ends, its session starting
  again (Stop does the same while a DuckDB Commit, Rollback or Refresh Schema waits on that read). Normalized DDL is written one file per object to
  `<cache>/lenz-sql/compare/<connection>/{tables,views,indexes,sequences,functions}/<schema.name>.sql` (a name too
  long for a file, or one changed to make it safe, is cut short or marked with a short hash of it, alike on both
  sides; in a macOS or Windows folder, one apart from another only by letter case is marked too), each folder emptied first, so an unchanged schema writes the same bytes and one added column changes one table file. SQLite
  and DuckDB's stored statements are pretty-printed one column a line; PostgreSQL's tables are built from its catalog
  (columns, defaults, NOT NULL, constraints) and its views, indexes and functions come from `pg_get_*def`.
  Redshift's tables are built from `SVV_ALL_COLUMNS` (columns, defaults, NOT NULL), its views come from `pg_views`
  and its functions by signature from `SVV_REDSHIFT_FUNCTIONS`. Lenz
  Diff opens on the two folders: the GUI starts `lenz-diff` in its own window, the terminal app runs `lenz-diff-tui`
  in the same terminal and returns when it quits. Both are looked for beside Lenz SQL; when missing, a dialog
  names the path. Not compared: SQLite triggers, DuckDB macro defaults, PostgreSQL tables without columns, and
  Redshift's constraints, distribution and sort keys, encodings and function bodies. A folder side must use the same layout. A side with a write transaction open is refused
  until Commit or Rollback; Allow Writes and Read-Only wait for a running compare.
- Keys: F7 opens Lenz SQL's command menu: a filter field (every word typed must be in a command's name; Page Up/Down
  reach the list's ends while Home and End move the caret), then the commands under their groups' headings (Run,
  Results, Edit Rows, Database, Connections, Library, Lenz SQL), each with its key at the right, a disabled one with
  its reason; the box keeps the whole menu's height as it narrows. Lenz Code's own menu stays on its keys; a key
  that works in one place only says so ("Ctrl+S in the grid", "F4 in the panel"). Every centred dialog has a × at
  its top right that closes it, as Esc does. F6 moves between the editor and the result grid, and from the Database panel back to the editor (arrows, Page Up/Down, Home/End, `s` sort, `/`
  filter, `f` fetch, `A` fetch all, `#` count, `v` value, Enter or F2 edit, `n` NULL, Insert add a row, `D`
  duplicate, Delete delete rows, `u` revert, `P` preview, `=` and `F` column filters, Shift+F10 the grid's menu, `g`
  referenced row, Ctrl+S apply, `[` `]` tabs, Esc back). The list dialogs (Find, Snippets, Copy As) take typing
  in their filter and Up/Down/Enter; the form dialogs (bind parameters, a snippet's name, an import, a Production
  question) move with Tab, Shift+Tab, Up and Down, step a choice with Left/Right/Space, submit with Enter and close
  with Esc; both take clicks in both adapters. A Lenz SQL dialog, then a Lenz Code dialog, holds the keys.
- Text fields: the connection form's, Export's path, Compare's folder, Allow Writes' name, Query History's filter,
  the list dialogs' filters, the form dialogs' fields, the cell being typed in and the grid's filter keep a caret and a selection in the shared field model, as Lenz Code's popups do: Left/Right,
  Home/End, Ctrl+Left/Right by word, Shift to select, Ctrl+A, Ctrl+C, Ctrl+X, Delete and Ctrl+Backspace; a click
  places the caret, a double click selects a word, a triple click all of it, and a drag selects. Typing reaches
  Export's path and Compare's folder from any row; the arrows, Home and End move their caret only on their own row
  (a click in the field selects it). Query History's filter takes Home and End, and Page Up/Down move to the list's
  ends. A field with choices still steps with Left, Right and Space. The password shows as dots, its caret among
  them, and Copy and Cut there do nothing. The window pastes with Ctrl+V; the terminal pastes with its own paste keys
  (bracketed paste) and Ctrl+V says so; a pasted line break is dropped.
- The connection form's kind cards show each database's logo in the GUI (rasterized while the form is open and
  released when it closes; the terminal names the kind); the focus lights a field's row apart from its section's
  heading. The connection form takes the pointer in both: a click in a field focuses it with the caret at the click (a drag
  from there selects), a click on another row focuses it, a click on the focused Kind or choice row takes its next
  value, and a click on Test, Save or Cancel presses it. A terminal box too narrow for the 15-column labels narrows
  them, then leaves them out, so the focused field keeps at least its value's cells.
- Lenz Code's version control, language servers, its own SQL dialect and metadata, terminal, tests, project tabs,
  CSV and Markdown tools and About are hidden from its menus, keys and status bar in Lenz SQL. Lenz Code's
  settings, recent folders and drafts for Lenz SQL are kept under Lenz SQL's own folders.

A result with rows left keeps its cursor open for Fetch More until it is fetched to the end, its file runs again or
closes: meanwhile later statements on that connection read the same snapshot, and a database in rollback-journal
mode (not WAL) makes writers in other programs wait.

Gaps, in both adapters unless named: the panel's schema has no indexes, constraints, sequences or functions (Object
Details shows a table's); a result edits only by a primary key it shows (SQLite's rowid is not used); the panel cannot rename or delete a console; the terminal has no Panel button (Alt+1 and the title's × do it); a
connection renamed by hand keeps its folder only when the list gives it an `id`; query history is kept by the
connection's name, so a rename starts a new one; the terminal's list dialogs other than Find, Snippets, Copy As, the command menu and the menus, and the connection form, take the pointer only in
the text field taking the keys, so a click cannot choose one of their rows; the terminal shows no tooltips; Ctrl+Enter reaches the terminal app only where the terminal
reports modified keys, and some terminals do not report Shift+F9 (F9 always runs a statement, and Run File stays in
the F7 menu); quitting, or Reload Connections that changed the connection, with a write transaction open,
roll it back without asking;
a write transaction on DuckDB is seen by no other program, since the CLI holds the file's lock. DuckDB's Object
Details, Explain and editing queries (`duckdb_columns()`, `duckdb_constraints()` and friends) have not been run here,
for want of the `duckdb` CLI; SSH tunnels have been checked only against a failing `ssh`, not a live bastion. The results pane
uses Lenz Code's theme. About shows text without the logo. The terminal's schema diagram lists the tables with their
references named rather than drawn as lines, and both stop at 60 tables; Sessions is PostgreSQL's only.

Lenz Code also offers optional **Vim Editing**, independent **Relative Line Numbers**, offline JSON formatting,
richer Markdown source/preview styling, and explorer type-to-search in both adapters. See the
[editor controls](code/tui.md) for enabling and using them.

Lenz Code draft editing and Undo/Redo input are enabled by default in the terminal on Linux and macOS, in the Linux X11/Wayland GUI and in the macOS GUI. The Linux GUI checks its actual backend; other platforms stay read-only. Checkpoint23 activation remains a private candidate until the combined gate and performance acceptance. See the [Unicode composition limits](research/code-unicode-composition.md). Draft blame shows “Blame pending…” while current-text attribution is recomputed, and “Blame failed” on errors; commit actions stay unavailable in both states.

Lenz Code editing also covers several selections: Ctrl+Alt+Down / Up and **Select Next Occurrence** (Alt+J) add
cursors, typing, paste, Delete and Cut change them in one transaction, and Escape returns to one. Tab indents and
Shift+Tab outdents with the file's EditorConfig or project step; Ctrl+/ (or Alt+/) comments, Ctrl+Shift+Down/Up moves
lines, and Alt+Shift+Down/Up duplicates them—each one Undo step, with CRLF, mixed line endings and a missing final
newline kept in place. In YAML, Enter indents the new line by its line's structure and indentation is spaces only.
Haml templates use Haml tag/attribute completion, structural Enter indentation and a configured haml-lint
formatter through the same shared session in both adapters ([Haml editing](code/providers.md#haml-editing)).
ERB templates run as Rails compiles them (a Rails view with its helpers and strict locals) and Ctrl+Alt+L / Format
Document runs the project's configured erb_lint, alike in both adapters ([ERB editing](code/providers.md#erb-editing)).
Environment files (`.env`, `.env.*`, `*.env`) are highlighted as key/value data in both adapters, comment with `#`, pair
quotes only right after `=`, and are never expanded, run, formatted or sent to a language server; their bookmarks keep
only line numbers ([environment files](code/README.md#environment-files)). A snippet suggestion from completion expands with the file's indentation and line ending,
and Tab then visits its placeholders until Escape, a caret move, another tab or Undo ends it; the status bar says
which placeholder is selected. The [terminal editor guide](code/tui.md) lists the keys, the snippet behavior and
the terminal's modifier-key limits.

Syntax-parser and language-server problems are underlined in both adapters for the exact text checked; parser
errors remain available without a server. Inline messages follow the affected line; extra findings show `(+N)`.
Tabs show `!N` for errors (`?` while rechecking), and the explorer uses red names and `•` for files and folders
with known errors. The status bar names the problem at the caret, and F8 / Shift+F8 move to the
next or previous one. **Problems…** lists known reports across files; unopened files are not scanned automatically.
**Check Project Syntax** explicitly scans the current project inventory, with progress, cancellation and coverage.
**Show Quick Fixes…** (Alt+Enter; Ctrl+. in the VS Code
keymap) lists the server's fixes at the caret: Enter applies one to this file as a single Undo step, and fixes that
would change other files, create or delete files, or run a server command are listed with the reason and never applied.
**Format Document** (Ctrl+Alt+L) and **Organize Imports** (Ctrl+Alt+O) apply the language server's result as one
Undo step, and the project's format-on-save formats before Save writes; see the
[terminal editor guide](code/tui.md) for what is refused and when Save writes nothing. Python files run the project's
configured ruff or black instead (Pyright does not format), in both adapters alike; Server Details names the Python
environment Pyright uses ([Pyright](code/providers.md#pyright-python)).

**Restricted mode** works alike in both adapters: until you trust an opened folder, Lenz Code runs no code from it.
Language servers that run a project's code (rust-analyzer, typescript-language-server, Ruby LSP, JDT LS, Kotlin LSP,
gopls) and the project's own programs (typescript-go's `node_modules/.bin/tsc`, a configured Python environment's
interpreter and formatters, erb_lint, haml-lint) stay off with the status "Off until you trust this folder". The first
time one of them would start in a folder never asked about, the shared folder-trust dialog asks once, naming the folder
and what would run: **Stay Restricted**, **Trust** or **Trust Parent Folder** (not offered for the file system root, the
home folder or a folder holding it, a folder every account can write to, or another account's folder). Escape stays
restricted; Tab and Shift+Tab move the focus, and Enter right after takes the focused choice (any other key, text or
paste puts the focus back on Stay Restricted, so typing into the dialog never trusts); a click on a button works too.
The GUI also takes Alt+T and Alt+P; the terminal does not, since a terminal without the kitty keyboard protocol sends
Alt+T as Escape then T (a parity difference in shortcuts only). It asks only about the opened folder: a tool held back
outside it, or in a folder inside it answered on its own, stays restricted silently. The dialog takes every key before
the editor, wraps and scrolls in a narrow terminal (Up/Down, Page keys, Home/End), and the answer is remembered, and
followed by every open window. A **Restricted** item in the status bar (both adapters) and **Folder Trust…** in the
Language Servers menu, F10 and Find Action open it again; **Trust Project Tools in This Folder** and **Stop Trusting
Project Tools in This Folder** stay in the same menus ([folder
trust](code/providers.md#project-tools-and-folder-trust)).

## AI features

**AI Features** (the application menu, F10 and Find Action) is the setting every AI feature below waits for. It is
off until you turn it on, and both adapters read the one saved setting (`ai_features` in `settings.json`). Lenz SQL
has neither the setting nor the AI commands: they ask about a project folder, and it opens none. While it is off the setting is the only AI entry: AI Agents…, Reload Agents, AI Chat, Lineage, Sketch and
Record Values are in no menu, Find Action list or shortcut list, the status bar names no Agent, no AI pane, dialog,
value chip or fade shows, and Lenz reads no Agent file and starts nothing for an Agent. Turning it off stops a
running question or Recording as Cancel does and closes the chat, the Lineage, the Sketch and its Case picker, AI
Agents… and a first-send confirmation; turning it on again reopens none of them. While files a Recording added wait for Keep or
Remove the setting stays on and its row says so: it neither deletes nor keeps a file for you. Another window that
is already open keeps its own state until it restarts. A build without the `ai` Cargo feature has neither the
setting nor the commands.

**AI Agents…** (the application menu, F10 and Find Action, with AI Features on) opens the same
shared dialog in both adapters: the Agents in `agents.toml`, with their kind, model, local or remote and status; Add,
Edit, Test, Set Default, Delete and Reload; first use offers the Agents found on this machine (Claude Code, Codex, Pi,
local servers) or another kind. The form's fields, validation, focus and keys are the core's: Tab and Shift+Tab or
Up/Down move between fields, Left/Right (or Space) change a choice, Enter saves, Ctrl+T tests, F4 lists the endpoint's
or Pi's models, Escape steps back and then closes. An API key is masked, never copied or cut, and goes to the OS keyring (or
the file or variable chosen); only `agents.toml` and that store change. Tests and model lists run off the input
thread, and a closed dialog's result is dropped. Nothing is read at startup: after the first AI command, an **AI:**
item in the status bar (both adapters) names the default Agent, in the error colour when it cannot answer, and a click
opens the dialog. The dialog takes every key before the editor, scrolls in a short terminal (the wheel, or the focus
moving) and a click outside it keeps it open. The terminal takes a paste as one insertion into the focused field; a
click on the selected Agent edits it, where the GUI uses a double click (a parity difference in pointer use only).

Code leaves this computer only through an explicit AI command, under the project's rules from `agents.toml`, which are
the core's in both adapters. A project set to **Local Agents Only** (O in the dialog's list) runs only local Agents;
Codex runs only in a folder whose project tools are trusted, since it may run commands there, and the status bar's
Agent follows the folder's trust. The first time a project's code would go to a remote Agent's destination, the same
confirmation opens in both adapters (**Send code to a remote Agent?**): it names the feature, what is sent, the Agent
and where it sends it; Enter or S sends and remembers the destination for that project, and Escape, C or a dismissal
sends nothing. Outside a project folder it asks each time. **Forget Consent** (F) makes the project ask again. The
confirmation takes every key before the editor and keeps its buttons in tiny terminals.

**Pi** (`pi` 1.10 or later) brings any model it is set up with, one on this computer too. Its Agent names one
(`provider/model`, from List Models; a thinking level such as `:low` may follow): Lenz never falls back to pi's own
default, asks nothing before pi reports that it runs the named model with Lenz's tools only, and stops it otherwise.
Lenz starts pi in an empty folder of its own, without its built-in tools, its MCP support, its saved sessions and
anything from the project (settings, extensions, `.mcp.json`, `AGENTS.md`); your own pi extensions still load, since
pi's models may come from them, but a tool they add cannot run and a dialog they open is dismissed. Lenz cannot tell where pi's model runs, so Pi counts as a remote Agent: it asks before
sending a project's code, once for each model, Local Agents Only refuses it, and values a Recording saw are not sent to
it. A local server set up as an OpenAI-compatible endpoint has none of these limits.

**Claude Code and Pi run as one process for each chat.** A Lineage, Sketch or Recording asks the same running process as
the chat that was shown when it started, so
a later question is sent only what that process was not given yet, and is told which of the files it knows changed
since. It starts at the first question, never with the app, and holds about 150 to 170 MiB while it rests. One
question of a chat runs at a time: a chat question asked while that chat's Lineage or Sketch runs waits (`Waiting for
another question to finish…`), and the other way round; the questions of other chats run beside it. A window runs at
most four processes: one more ends the one that rested longest, and while four work it waits. Cancel stops the question
and keeps the process. It ends when its chat is deleted, with opening another folder, turning AI Features off, closing
the window, or an hour without a question, and once it holds
100,000 tokens or Pi summarized it; a changed Agent or model starts its own. The next question then starts a new process, with the
chat's earlier turns as text. Codex, OpenRouter and local servers start afresh with each question.

An Agent's **Token limit per question** (200,000 unless set) counts what a question adds: the text sent, what the
Agent reads for it and what it writes. What the Agent re-reads of the conversation from its cache is shown beside it
(`re-read from cache`) and not counted: it costs a small part of the price, but grows with the conversation. A question
also ends after 40 turns or 15 minutes. Near the end Lenz tells the Agent, and the last four turns (or the last tenth of
the tokens) take no more lookups, only the answer, so that a long search ends with what it found. Codex is told about its
tokens only once its run is over, so it gets no such warning. A read of more than 200 lines gives the first 200 and where to read on.

**Navigate › Lineage** (with AI Features on) asks the project's Agent about the name at the caret: **Where Did This Come
From?**, **Where Does This Go?**, and the narrowed **Why Can This Be Nil?** and **Writes Before Here**. The core runs the
question for both adapters: a cached answer that still matches the code, else a question that says where the name is and
holds no code (Lineage, Sketch and Recording alike; only an Agent without tools, an endpoint in **Guided** mode, is sent
the code around it), the confirmation above for a remote Agent, the Agent with Lenz's read-only tools, Lenz's checks and the cache. **Cancel
Lineage** stops the one on screen; asking the same again or opening another folder drops the old answer, and an answer whose asked line was
edited meanwhile is refused.

The answer opens as a canvas (below) in an editor tab of its own (`Trace back: count`, `Trace forward: qty`, `Why nil: count`,
`Writes before: count`), with the whole height of the pane. Every Lineage and every Sketch has its own tab, and several can work
at once; only the same question asked again is answered in the tab it has. A new one opens in the pane that already shows a
canvas or a Sketch, so the code beside it stays, else beside the active tab. The tab moves, splits and closes as any does, Back
returns to it, and closing it closes the Lineage, which the chat's card opens again. A command means the one on screen, else the
one used last, and the editor's marks follow it.
**Split Right** puts it beside the code. While the Agent works the tab shows what it does now, with a light moving over
that row, the time and tokens so far, its last reports and **Cancel**. A trace's canvas also has **Record** (**Stop
Recording** while one runs) and, at a stop a Recording saw more than once, **‹ Hit** and **Hit ›**.

In the code, the line of the stop the user is on is lit across its width, on every row when it wraps, with **▶** in the
gutter. Each stop's value is a chip at the end of its line (`e.g. qty = 3`): blue, yellow where the stop changed it,
error-coloured when Lenz's arithmetic check disagrees. All of them show until the first step is taken, then those so
far. A problem on that line takes precedence, and the chip takes precedence over inline blame. The marks follow edits: a
line typed above moves them, a stop whose own line was edited loses its chip and reads **Changed since**, and undo
brings it back.

**A canvas** shows code as stops on a line, in the order they happen, in both adapters. A trace is one, and so is each
drawing an Agent makes in a chat: ask for a diagram, or how something works, and it draws one with the `draw_canvas`
tool. Lenz checks the drawing (its places, names and ways), tells the Agent what to fix, or shows it at once, before
the answer: in a tab of its own, in front while the chat has the keys (which stay there) and behind the code otherwise,
and as a row under the question that opens it again. A drawing under the same name replaces the one there and keeps what the user opened and hid. An Agent in
Guided mode has no tools, so it cannot draw. A chat keeps up to 16 canvases.

- **The lines.** The longest way is the trunk at the left, the others run beside it, at most 12; in a trace that has more,
  those share the last place. A way is solid where Lenz finds the hand-off in the code and hollow (`┊` in the TUI) where
  only the Agent says so; a key under the last stop says which is which. A call counts when it is written on something
  named after the type or file of the function it goes to, within them, or when that is the only function of its name in
  Lenz's index. It is a check of the text: a variable named after one type that holds another can still mislead it. Steps
  inside one function are not calls, so ways between them stay hollow. A check that can end early is closed into one row
  under its stop, and a loop says which stop it goes back to.
- **A stop** has its name, its value and its file and line. Opened, it shows the lines of code around it in their syntax
  colours with its own lit, the Agent's words, **So far** (each name's value at this point, `5.00 → 7.00` where a stop
  changed it) and **Go to Code**. In a pane from 840 pixels or 100 columns on, the words and So far of the stop the user
  is on stand in a column at the right instead. `e.g.` marks the Agent's example; only a value Lenz recorded itself has a
  ground of its own. **Changed since** marks a stop whose code was edited, **Not found** one whose code is gone. Of lines
  that stood twice in their file Lenz does not take the other for the edited one.
- **Keys**, in both: Up/Down or Left/Right step, Home/End go to the first and last stop, Page keys scroll, Space opens or
  closes the stop, Enter goes to its code, H hides it, L shows only its line, A shows all again, C adds it to the chat. A
  stop opened by a step closes with the next one; one opened by Space or a press stays open. Plain typing and pastes go
  nowhere, and every other shortcut works as in any tab: Escape does not close it, Close Tab does. Each is also a
  command in both menus.
- **The mouse.** A press on a stop goes to it and opens it, a second one closes it, and a double press goes to its code.
- **Go to Canvas or Sketch** brings the one used last to the front with the keys, and from there the chat's next one. The
  stop's file opens as Go to Definition opens one, and Back returns.

Canvases are kept with their chat and open again after a restart, checked against the code as it is now. What a later
Lenz wrote into one, this one leaves as it is, whether or not it can draw it. They are not files yet, and an Agent can draw only stops in an order: maps, states before and after a change, and one method's cases
are refused for now.

**Claude Code in Lenz's terminal** works together with Lenz (with AI Features on, on Linux and macOS). Start it with
**Start Claude Code** in the Terminal menu, or type `claude` in any terminal tab of Lenz. It is your own Claude Code, with
its sign-in, settings and permissions; Lenz changes none of them. The same in both adapters:

- **It asks first.** Once for each project Lenz asks whether the two may work together, and says what goes out: the lines you
  select, the places you ask about, the errors it finds and which files have unsaved edits. Start Claude Code asks before it
  starts. For a `claude` you typed, the status bar says `Claude: asks to connect`; choose it, or **Connect Claude Code…**, to
  answer. No question opens by itself, so what you type in the terminal never answers one. **AI Agents…** takes the answer
  back, and Claude is told that nothing is selected any more. With **Local Agents Only** the project connects to none, and the commands say why.
- **The status bar** says `Claude: not connected`, `asks to connect`, `ready` or `working`, and `new Walkthrough` or
  `new canvas` until you have opened what Claude showed while you were in the editor. A press does what comes next: it starts
  Claude Code, asks, opens what is new, or goes to its terminal tab.
- **What Claude gets.** The lines you select, as you select them (over 64 KiB only where they are); with each prompt, the names
  of files with unsaved edits; and the errors Lenz finds in a file when Claude asks for them. **Ask Claude About This** (the
  selection, else the caret's line) and **Ask Claude About This File or Folder** (the explorer) put a reference into Claude's
  prompt and go there; you write the question and send it.
- **What Claude can do in Lenz.** One thing: show code, as the Walkthrough below. Ask "how does checkout work? show me". It
  reads and changes files with its own tools, as in any terminal. Lenz does not show its changes yet: in manual mode Claude
  Code asks about an edit in the terminal, although it also prints `Opened changes in Lenz Code`.
- **How they find each other.** Lenz listens on a port of this machine only, and takes no request without its secret. Its own
  terminals have the secret, and so does a lock file that only you can read, in Claude Code's `ide` folder, as other editors
  keep one. That file and a private folder are there for as long as the window is open. What a killed Lenz leaves there, the next one removes. A `claude` in another terminal can connect with
  `/ide`; it hears of selections and errors, but has no Walkthrough. With AI Features off none of this exists. A terminal tab
  keeps the secret it started with: after AI Features or Local Agents Only went off and on again, open a new one for `claude`.

Tested with Claude Code 2.1.351. Part of the connection is not in its documents, so another version may not connect; it then
works as in any terminal. Not on Windows, where Lenz has no terminal yet.

**A Walkthrough** is a canvas shown in the files it tells of. One that Claude Code draws from Lenz's terminal opens so while the
terminal has the keys; an edit under way is left alone, and the status bar keeps `Claude: new Walkthrough` until you open it. **Show in Files**, in both command menus, does it for the canvas in
front, else for the one Claude Code or the Agent drew last. Both adapters show the same, from the same core:

- **At the code.** Each step's number stands beside its line, the one you are on filled; the line down to the next step is
  strong where you have been and solid where Lenz finds the call in the code, else hollow. An arrow goes to the line a step
  ends at, and a button after the line (`3 in pricing.py`) to a step in another file. The explorer counts the steps of each
  file (`4 steps`). An edit moves the marks with their lines; a step whose code is no longer what was told says
  **Changed since**.
- **Over the code.** The title, `Step 2 of 5`, and **Previous**, **Next**, **Show as Canvas** and **Close**. In a narrow pane
  Show as Canvas is only in the menus, then the title is cut and the buttons become signs (`‹ › ×`).
- **The notes.** Right of the code where the pane has room for both, each beside its line; a press opens one. Else only the
  open one shows: in the GUI over the code under its line, in the TUI in rows of its own at the pane's foot, at most two
  fifths of it, one row in a pane lower than eight. Longer ones scroll, by the wheel, or by PageUp and PageDown after Focus
  Breadcrumbs (with Breadcrumbs off by the wheel only; Show as Canvas has the whole text too). **Ask Claude About This** puts the step into Claude's prompt without sending it.
- **The keys.** Next and Previous Step (Alt+Shift+N and Alt+Shift+P) work from the file and from the terminal, and leave the
  keys where they are, as a press on a number, a note or a button does. Escape in the file closes a note that takes room
  from the code; with Vim Editing, once Vim has no use for it.

Parity gaps of the Walkthrough: the TUI has no circles around the numbers and no dotted line from a step to its note, which
has the step's number before its title instead; its line for a way Lenz does not confirm is broken, not hollow; the buttons
over the code are reached by their commands or the mouse there, where the GUI also has Tab from the breadcrumbs.

Parity gaps of the canvas, none of them in what it says or does: the TUI draws everything in the terminal's own font,
where the GUI sets titles in IBM Plex Sans and an Agent's words in Literata; it has no rounded cards and no outline
around an example value or a wrong one, which the words `e.g.` and `gives …` tell instead; a second line of the same
hue is grey; and nothing shows the pointer over a stop or a control. Neither adapter has motion.

**Navigate › Sketch** (with AI Features on) retells the method at the caret for one Case. **Sketch for Case…** opens
the Sketch in an editor tab of its own (`Sketch: cost`) in both adapters, with the keys on its Cases: one chip for each Case proposed
from the parameters' types, the branches on them and the call sites Lenz read (`:express · 2 callers`), then
**Other…**, which opens the Case picker to type any `subject = value`, and **Compare**. A click or Enter on a chip asks
that Case, and another chip shows it in the same tab, as does the command asked again in that method. The core runs the Case as it runs Lineage (cache, Context
Pack, remote confirmation, Agent, checks).

The page has the look of a canvas. On the left is the method as written, in its syntax colours, with a line for the Case
in its gutter: thick where its lines run, thin where it passes lines that do not, and a mark where a line of the list
comes from. On the right is **What runs**: the method retold for that Case, each line with the number it comes from and
its illustrative value (`e.g. 21`). Cases and lines are never cut: a long one goes on in the next row, as
many as it takes. A long value takes two rows until the user is on its line, where it stands whole.

Lines that do not run are softer and marked, in the method and in the editor's gutter: **×** where Lenz proved it from
the branches, **~** where only the Agent says so; the last row says what each sign means. Stretches Lenz proved start
folded into one row (`Lines 35–52 cannot run, proven by Lenz`); those only the Agent leaves out stay open. A press on
that row, **Hide Left Out** over the method, F and **Hide / Show Left Out Lines** in the command menu open and close them. Selecting a line lights the lines it comes from in
the method and in the editor, as a trace lights its stop's line, and a press on a line of the method selects the line that
comes from it. **Changed since** marks a line whose code was edited.

**Compare** (C in the tab) lets a chip pick a second Case. Both have a line of their own colour through the method, which
part where the Cases do and share a mark where both stop. The list has each line once: a value that differs shows both,
each beside its Case's colour, and a line only one has says so (`only :express`), with the count of shared and differing
lines above. **One Case**, or a press on the first Case's chip, drops the second.

Keys in the tab: Left/Right/Home/End choose a chip and Enter asks it; Down goes to the lines, where
Up/Down/Home/End/Page keys select, Left/Right switch a Compare's sides, and Up on the first line goes back to the
chips. N goes to the chips from any line, C turns Compare on or off, F folds what does not run or opens it, and Enter on
a line, **Go to Code** or a double press opens its code; plain typing and pastes go nowhere. **Go to Canvas or Sketch**
brings the one used last to the front with the keys, and with none open the one closed last, while its card is in the
chat. The Cases, the method and the list scroll by themselves. Below 700 pixels (the GUI) or 84 columns (the TUI) of room
the list stands alone, with the code of the line the user is on under it; in a low pane the last row goes first, then the
Cases, until N brings the keys back to them. The Case picker lists long names whole, in rows.

Parity gaps, none in what it says or does: the TUI draws the lines as a commit graph has them (`┃` runs, `│` passed,
`○━○` both), puts a chip in `[ ]` in place of a card and shows the Case the keys are on by its ground in place of a ring;
only the GUI shows the pointer over a chip or a line.

**Sketch Class for State…** (with AI Features on) does the same for the class, module or object at the caret, for one value
of one of its fields. A Rust type is its struct with every impl of it in the file, and a Bash file is its own module.
Its chips are states proposed from the fields' declared types and values, the branches on them in every method, and the
constants the class's code assigns them (`:paid · 1 write`); **Other…** takes a typed one. The Agent retells each method
that runs in that state, grouped by method, and the fades run across all the methods. Compare picks a second state.
Parity gap: none in behaviour. Not read: fields set through setters or reflection, and a Rust struct declared in
another file.

**Navigate › Record Values…** (with AI Features on; the Lineage's Record) replaces a shown Lineage's example values
with values from one real run, in a trusted folder whose asked file's language has a recipe. The core runs it for both
adapters: the Lineage's Agent writes a driver to the recipe (Lenz checks it), and the plan's dialog names what runs,
where, the files it adds and changes, the stand-ins and the whole driver. R runs it; Escape, C, Cancel or a dismissal
runs nothing, and Enter answers nothing in either adapter. A driver that changes project files runs in a throwaway Git
worktree, removed after success, failure or Cancel. The driver runs in a terminal tab with its output visible;
**Cancel Recording** (the tab's Stop) stops it and records nothing. Values come only from the probes' file named by
`LENZ_PROBE_FILE`, bounded, cut when long and with secrets redacted. The steps' chips then show the recorded hit (`count
= 5 (hit 1 of 2; the Agent said 3)`) or `not reached in this run`, and **Previous / Next Hit** (the tab's hit
controls) walk a step's hits in a loop. Each file the run added is offered in turn: K keeps it, and R, Escape, a dismissal or
Remove removes it unless it changed since. A file from a worktree reaches the project only when kept. Lenz has no commit
panel: kept files are named in the Activity Log and show in Git's local changes. Parity gap: none.

**View › AI Chat** (with AI Features on) is a conversation with the project's Agent about its code. It can
propose changes to that code (below); no answer writes a file. The core keeps the conversation, its references and the composer's text, and runs
each question as it runs a Lineage: the Agent chosen for `chat` under `[routing]` in `agents.toml` or the default, a
Context Pack, the first-send confirmation for a remote Agent (one at a time: a question asked while another waits is
refused), Lenz's tools and the same token limit. A question goes with its references, at most twelve: the
editor's file, or the lines of its selection, follows the editor until it is removed or kept (an image or a binary
file is not followed: the Agent could not read it); **Add Selection to Chat** keeps the editor's file or selected
lines (first in the editor's right-click menu while code is selected) and gives the composer the keys, so the question
can be typed at once, and **Add to Chat** (the explorer's menu) keeps
the highlighted file or folder. An `@` in the composer lists the open files, and letters after it the project's files
and folders, at most eight, ranked as Go to File ranks them; `@cart.rb:10-20`, or `:10`, lists the files that have
those lines. Up and Down choose, Enter, Tab or a click attaches the choice and puts its name where the `@` word was, and
Escape closes the list. Enter sends nothing while a name is still being looked up. In the GUI a file or a folder
dragged from the explorer, a tab, or files from a file manager attach when released over the pane, which says **Drop to
attach**; what is not in the project is left out, with a message. Parity gap: the terminal app has no dragging onto the
chat; `@` and **Add to Chat** attach the same.

The chat sends references, not code: the question names each file, folder and range of lines, says which file is open
in the editor and where the caret is, and the Agent reads what it needs with Lenz's tools, unsaved edits included. An
attached file or line that does not exist fails the question before it is sent. Only an Agent without tools (an
endpoint in **Guided** mode) is sent the code, since it can read nothing: what the user attached first, the editor's file
last and shortened around the caret, and for a folder the names of its first forty files.

The earlier turns of the conversation go with each question while they fit, or stay with Claude Code's or Pi's
running process. The answer is Markdown
with the lines it cites; a cited line opens at the line it had when the answer came. **Cancel Chat Answer** stops a
running question, **New Chat** starts another conversation with the typed text, and **Copy Chat Answer** copies the newest
answer as the Agent wrote it. A conversation keeps its newest sixty turns and runs beside a Lineage or a Sketch. The
answer arrives whole, not as it is written.

Asked to change code, the Agent gives Lenz each replacement (`propose_change`), and the answer comes with the changes
under it: one for each place in a file, with its lines before and after, its place (a click opens it) and how it
stands: **Proposed**, **Applied**, **Undone**, or **Changed since** where the code there is another now. **Apply** and
**Undo** are beside each, **Apply All** and **Undo All** above more than one, and **Apply Chat Changes** and **Undo Chat Changes** in the menu do
the same for the newest changes of the shown chat from the keyboard. A change of more than two lines folds, and one longer than
fourteen starts folded. They go into unsaved drafts, as Rename Symbol's do: a file no tab has opens in one behind the
shown tab, the editor's own Undo takes them back, and nothing reaches the disk before Save. Lenz finds a change by its
lines, so other edits in the file, a save, a refresh and a restart leave Apply and Undo working; where its own lines
were edited it leaves them alone and says so. How a change stands is read from the text itself, so an edit, an Undo
or a checkout shows there too. The next question tells the Agent which of its last changes are in the project.

**Edits: ask me** in the pane's last row (**Apply Chat Changes at Once** in the menu) switches that chat to **Edits: at
once**: the changes of an answer are applied as it comes, also when another chat is shown. It needs a trusted folder, is
each chat's own, and starts as *ask me* in a new chat and after a restart. A cancelled or failed question applies
nothing, and an answer Lenz kept although some of it did not check out only shows its changes. The control makes way for **Cancel** while a
question runs. The Agent changes files that exist, inside the project and outside Git's own folder; it cannot create, move or delete
one, and shows a new file's code in its answer instead. An endpoint in Guided mode has no tools and proposes no
changes. Parity gap: none; from the keyboard both apps apply or undo all of the newest changes, and a single one takes a click.

A project has any number of conversations. New Chat leaves the one before it working; when its answer comes, the status
line says so and **Chats** counts it (`Chats (1)`) until it is shown. **Chats…** (the pane's **Chats**) lists them in the
pane, the one used last first, each with how long ago that was or what it does now. Typing filters them by their names,
which are their first questions; Up, Down, Page Up, Page Down and the wheel move, Enter or a click opens one, and Escape
clears the filter and then goes back. Delete, or a row's **×**, asks in the list itself before it deletes; the last row,
or **Delete All Chats of This Project…** in the menu, deletes them all. **Delete Chat…** there is about the one that is shown.

Conversations are kept when Lenz ends. It starts with an empty one, and the list has the others, which nothing reads
before it opens. Each is a private file (0600) in `chats/` of Lenz Code's state folder (`$XDG_STATE_HOME/lenz-code`),
never in the project, in plain text: the questions, the names of what was attached, the answers with the lines they
cite, the changes they proposed with the code around them, and how each question ended. It is written when a question goes to the Agent and when it ends; one that still ran
when Lenz ended comes back as cancelled. The question being typed, the attached references and the log of a run are not
kept. Nothing is deleted by itself, and turning AI Features off leaves the files: Delete All Chats of This Project… removes them. Two
windows can open the same conversation; once both asked something in it, each goes on in a file of its own. A message
says when one cannot be written or read.

A Lineage or a Sketch asked while there is a chat (from the pane, the menu or a key) leaves a card in the
conversation: what was asked, and how it went (`Asking local…`, `4 steps`, the failure). The card of an open
Lineage or Sketch reads that from the view each time it is drawn, and its **Open Lineage** or **Open Sketch** brings
its tab to the front with the keys. When the view is closed, the same
control opens it again as it was, without asking the Agent, and marks the steps or lines whose code changed since. A view
closed while its Agent still worked says so and has nothing to open; of a Compare, the answered Case opens. A closed
view is kept as long as its card while Lenz runs, until another folder opens or AI Features are turned off. After that
the card keeps what it showed in words, without recorded values. A Lineage's then opens as a canvas in a tab of its own:
with the Agent's examples, checked against the code as it is now, to step through but not to record. A Sketch's has
nothing to open: ask again to see it. The canvases an Agent drew come back with their chat, too. A card is
no question: nothing is sent for it, it does not hold up a question, and it counts among the sixty turns.

A later question knows what the card's view shows, open or closed, at its place in the conversation: a Lineage's steps
with their lines, values and what happens there, a Sketch's lines for each answered Case, what changed in the code
since, and which step or line of an open one is selected. Of a card from before a restart it is told the words, and
that the code may have changed. One without an answer adds nothing. They share the quarter
of the Agent's budget that earlier turns get; a long one goes with its first rows and says so. The first-send
confirmation counts them. A value from **Record Values…** comes from a run on this machine, so only an Agent on this
machine is given it: any other gets the example it replaced. What that Agent then writes about it is part of the
conversation, which goes to the Agent you ask next: start a New Chat before asking a remote one if it must not.

The GUI draws the chat as a pane at the window's right, beside the files and above the panels: a title row with the
conversation's name, **Chats**, **New Chat** and **×**, the conversation, the references as chips, the composer and under it **← Trace back**,
**Trace forward →** and **Sketch**. Those three run Where Did This Come From?, Where Does This Go? and Sketch for
Case… on the name or the method at the caret in the file; the view that opens takes the keys, and one that cannot run
says why in the status line and leaves the keys in the composer. The line over them names what the two traces would
follow (`count, line 4`), or says to put the caret on a name. The pointer on one of the three says what it finds: in a
tooltip in the GUI, in the pane's last row in the TUI, where the terminal must report pointer movement; the empty
chat says the same in words. A pane too short for everything drops those rows first, then references. Enter sends;
Up, Down, Page Up and Page Down scroll; Backspace in an empty composer takes the last reference off; Escape returns
the keys to the text and leaves the pane open; AI Chat from the pane closes it. A chip's **×** takes the reference off, a click on the
followed chip keeps it, and once the chat stopped following the editor a `+` chip offers its file again. A cited line
opens with a click, and each answer has **Copy**. The pane's left edge drags, and **Widen Chat** and **Narrow Chat**
step it; the width is saved (`chat_width` in the layout). In a window too narrow for the files and the chat, the
pane shows only while it has the keys and takes the files' place. The composer is one soft-wrapped line and takes
typed and pasted text, not an input method's composition. The conversation's text is selected with the mouse: a drag
takes what it covers and scrolls past the pane's top and bottom, two presses take a word and three a paragraph, and
Copy (or **Copy Chat Selection**) takes it with wrapped lines joined again. A terminal scrolls on only while the held
pointer moves. What a running question says (its steps, what the Agent does now with a light moving over it, the time
and the tokens) changes under a selection, which then goes. While the pane has the keys, Find Action, F10 and the chat's own commands run, and other global
shortcuts wait until Escape. A menu opened from the composer and dismissed with Escape returns the keys to it, as
the first-send confirmation does, so what is typed next never lands in the document. One of the chat's own commands
chosen from that menu (New Chat, Chats…, Delete Chat…, Delete All Chats of This Project…, Cancel Chat Answer, Copy Chat Answer, Copy Chat Selection, Apply Chat Changes, Undo Chat Changes, Apply Chat Changes at Once, Widen Chat, Narrow Chat) leaves the keys in the
composer, AI Chat chosen there hides the pane, and any other command takes the keys where it goes. A press outside
the menu ends it where the press landed. Another panel that takes the keys (the explorer, Logs, the terminal, a
Lineage, a Sketch) has them until it lets go, and then the text has them: the pane takes the keys only by a press in
it or by AI Chat. Tab does nothing in the composer.

The TUI draws the same pane from the same rows at the terminal's right, beside the files and above the results
panel, with the same keys, controls, chips and commands; the core decides what each key and control does, so the two
adapters cannot differ there. The differences are the terminal's:
- The width is in columns, forty to begin with and saved as `chat_columns`. The border column drags, and Widen Chat
  and Narrow Chat step two columns, between twenty-four columns and what leaves the files twenty-four. With fewer
  than forty-eight columns for both, the pane shows only while it has the keys and takes the files' place; with fewer
  than twelve columns or four rows it is not drawn and the keys return to the text.
- The terminal pastes with its own paste keys (bracketed paste), and Ctrl+V says so. Copy uses the terminal's
  clipboard (OSC 52).
- There is no hover: a control looks the same until it is pressed. The wheel scrolls three rows.
- Bold, emphasis, code and cited lines are styled by cell, so a mark starts and ends on a cell edge.

In the pane, text that is not Lenz's own (an answer, a question, an Agent's name, a file name, an error an endpoint
returned) is laid out with U+FFFD in place of each control character and each character that reorders or hides
text, in both adapters, so an answer cannot disguise a file's name there. The terminal draws no control character
anywhere, so a run's report in the status bar or in Logs cannot drive it either. Copy gives the answer as the Agent
wrote it.

The chat's own tests in each adapter cover its keys, clicks, wheel, edge drag, focus hand-offs to the explorer, Logs,
the terminal and the text, a dialog over it, a running, cancelled and failed answer, narrow and tiny sizes, a window
with no project, hostile text, a dark and a light theme and AI Features off; the TUI's check each text cell of the
pane for 4.5:1 against its ground in both themes, and the GUI's also cover a split and the find widget beside it.

The AI features are replayed through both adapters with the same keys and command-menu choices (`parity_tests` with
`gui-test`), comparing the core state after each input and both projects' files at the end:
- AI Features: Sketch a Case, turn the setting off from each command menu, wait for late work to change nothing,
  then turn it on again.
- AI Agents…: set an Agent up and confirm the first send.
- Lineage: ask from the menu, open another file while the Agent works, Cancel, drop the late answer, ask again from
  the origin, step through its canvas with arrows, Home and End, open a stop's code with Enter and go back, ask the narrowed Why Can This Be Nil?, then close.
- Sketch: open it, type a Case through Other…, pick a second from the chips with Compare, select lines across
  both, go back to the chips, dismiss the picker, open a line's code with Enter and return with Go to Canvas or Sketch, then close.
- Sketch Class for State…: pick a proposed state, compare it with a second, go back to one, then close.
- Record Values…: cancel the plan, run it and check the recorded chips, cancel a running driver through the
  terminal's Stop question, and Keep and Remove the files a run adds.
- AI Chat: open it from the menu, type a question and send it, choose a chat command and another command from a
  menu the composer opened, press Copy, a cited line, the chips and their ×, Add Selection to Chat, Cancel a running
  answer and drop the late one, New Chat, then hide the pane from the menu and with ×. Each adapter's own drawn
  controls are pressed, and who has the keys is compared after each step.
- Changes from the chat: apply one of two by its control and the rest from the menu, undo both, apply one again, save
  it and undo it after the save, comparing the drafts, the tabs and the files' bytes. Folding, opening a change's place and the
  switch to *at once* are covered by each adapter's own tests.
- Several chats: ask in two, filter the list and open one with Enter and with a click, Delete All Chats of This Project… with Keep, then
  Delete from the keys and from a row's ×. A chat known only from disk: list it, open it, and delete it.
- Asking from the chat: press ← Trace back with the caret on no name and then on one, compare the card while the Agent
  works and when it has answered, take the keys back with AI Chat, press the card's Open Lineage, close the Lineage's
  tab, open it again from its card and with Go to Canvas or Sketch, and ask about it in the chat. A Sketch asked from the pane is covered by each adapter's own tests.
- Canvases: a drawing lands while a question is typed, then open it from its row, open, hide and step through its stops,
  show one line and all again, add a stop to the chat, go to a stop's code and edit it, draw it again under the same
  name, open another folder, and open it again from the chat on disk.

Clicks elsewhere, the wheel, tiny windows, the hit controls and One Case are covered by each adapter's own tests
rather than this replay. No behaviour gap was found beyond the presentation differences named above.

Ruby files record with a scratch driver outside the project, so a Ruby Recording adds and changes no project file. Its
driver requires Lenz's helper (`LENZ_PROBE_HELPER`), which watches the steps listed in `LENZ_PROBE_STEPS` with a
`TracePoint` and reads each value after its line ran, a `def` or block line's parameters as the call starts, and each
pass of a loop as a hit. A Rails app (`bin/rails`) runs it with `bin/rails runner` and Spring off; a project with a
`Gemfile` and `Gemfile.lock` runs it with `bundle exec ruby`; any other project runs it with `ruby`. Bundler runs frozen
and never writes the lockfile, so a `Gemfile` without one runs plain `ruby`. The run uses the Ruby that
`providers.ruby-lsp` selects, as the Tests tab does; Rails runs with Bootsnap off, though Rails may still append to its
log. Checked with Ruby 3.1, 3.2 and 3.3.

Python and Bash files record the same way, each with its own helper. Python's (`lenz_probe.py`, `sys.settrace`) runs in
`with lenz_probe.record():` on the project's interpreter: the environment Pyright's settings configure, else the
project's `.venv` or `venv` (activated), else `python3` on `PATH`. Bytecode caches stay off, so importing the project
writes no `__pycache__`. Checked with Python 3.11, 3.12 and 3.13. Bash's (`lenz_probe.sh`, Bash 4.2 or later, `DEBUG`
and `RETURN` traps) runs a script with `lenz_probe_record source "$PWD/deploy.sh" staging`, or a function; it works
under `set -euo pipefail` and counts loop passes as hits. A Recording's stand-ins (for Bash always `rm`, `mv`, `curl`,
`wget`, `git`, `ssh`, `scp`, `rsync` and `sudo`, plus any the Agent names) are programs Lenz puts first on the run's
`PATH`. They log their arguments and change nothing, so `rm`, `command rm`, `xargs rm` and child scripts all reach them.
A command named by its full path (`/bin/rm`) is not replaced; the plan shows the whole driver before anything runs.
Platform gap: on Windows, Lenz writes no stand-in programs.

JavaScript and TypeScript files record with a scratch ES module driver run by `node`, found on the `PATH`
that `providers.typescript-language-server`'s environment gives (else the inherited one). Its helper (`lenz_probe.cjs`, Node 18 or later) runs the call in
`await probe.record(() => ...)` while a worker thread debugs the main thread through Node's inspector: a breakpoint at
each step, stepped over and read in the same frame, so values survive an `await`, and a function line reads its
parameters. A dotted name is read through data properties only, so no getter runs. TypeScript runs with Node's type
stripping (`--experimental-strip-types`, Node 22.6 or later), which keeps every line in place, so no source maps or
build step are involved; checked with Node 22 and 24. TypeScript that needs more than removing types (enums,
namespaces, decorators, path aliases), code that needs a bundler or JSX, and code that only runs in a browser are not
recordable: the Agent says why, and the Activity Log shows "Recording: not recordable: ..." with nothing planned or run.
A step on a line that throws out of its function is left unread.

Java and Kotlin files share one JVM path: a scratch Java driver that defines `record(...)` and makes the call in it.
Lenz's helper (`lenz_probe.java`, JDK 17 or later, run by the JDK's source launcher) builds the project first, never
into the project itself: a Maven project (`pom.xml`) has its dependencies resolved by `mvn dependency:build-classpath`
and `src/main/java` compiled by javac; a Gradle project (Java or Kotlin) is built by Gradle with every build folder,
its project cache and Kotlin's `.kotlin` folder moved into the Recording's work folder; any other Java project is
compiled by javac alone, with the jars in `lib/`. The plan names the build and how long the last one took, and the
Activity Log the build's time. The helper then runs the driver under the JVM's debugger (JDI) and reads each step as
its line ends, a method's own line its parameters; a value shows as its `toString()` when its class overrides it (with
every breakpoint off meanwhile), else as its fields. The JDK is the one `JAVA_HOME` names in the Java language
server's environment or Lenz's, else `java` on `PATH`. Kotlin records only in Gradle builds; the driver calls Kotlin
code as Java sees it (`CartKt`, `Companion`). Limits: multi-module Maven builds whose modules depend on each other,
sources a build plugin generates, and code only a framework container can construct are not recordable; Gradle runs
without its daemon, so each build starts cold; code on other threads than the one calling `record` is not recorded.
Checked with JDK 21, Maven 3.9 and Gradle 8.14 with Kotlin 2.0.

Rust files record with a test module rather than a scratch program, so the driver can use private items: the Agent
names an existing `.rs` file of the project, and the plan shows it under Changes. In a throwaway Git worktree that
carries the uncommitted changes (tracked edits through `git stash create`, which touches no stash or index, and new
files that Git does not ignore, up to 64 MiB), Lenz appends `#[cfg(test)] #[path = "..."] mod lenz_recording;` to that
file's end, so every existing line keeps its number. Lenz's helper (`lenz_probe_gdb.py`, Python 3.8 or later) builds
the package's tests with `cargo test --no-run` in a `lenz-recording` profile (full debug info, no optimisation) in the
project's own target folder, so later builds reuse the dependencies; `cargo clean` removes it. A lock file Git ignores
is copied from the project into the worktree. The helper then runs the driver's `record` test under gdb (`rust-gdb`
when installed) and reads each step as its line ends, a function's own line its parameters, as gdb prints them. The
run uses rust-analyzer's environment, so it finds the same `cargo`. Limits: Linux only (macOS's debugger is lldb and
Windows has neither); a block's tail expression line (`count` before `}`) is left unread; code on other threads than
the test's (a multi-thread runtime's tasks, thread pools) is not recorded; `no_std`, embedded, WebAssembly and
proc-macro crates are not recordable. Checked with Rust 1.97, gdb 15 and Python 3.13.

## Draft marks, Find and the explorer

The editor's gutter marks the draft's changes against a named baseline in both adapters: **M** (blue) for a modified
line, **A** (green) for an added one and **D** where lines were deleted above, each a letter and not only a colour.
Tracked files compare with HEAD (unsaved edits included, so Save keeps the marks), new files say they are new, and
files outside Git compare with the last save; Status details names the baseline. See the
[terminal editor guide](code/tui.md) for the cells, the timing and the limits.

Find in the current draft also replaces: both adapters open find with Ctrl+F (seeded from a one-line selection or the
word at the caret), show the replace row on Tab, its chevron or Ctrl+Alt+R, Enter replaces the current match and
selects the next, Alt+A replaces every listed match, and Alt+Enter lists every match while find keeps its keys (there
it is not Show Quick Fixes; in the VS Code keymap it selects every match and Alt+M lists them). Both draw the same
buttons with the same tooltips, from the core: previous, next, Find in Selection (Alt+L), close, Match Case, Whole
Word, Regular Expression, Preserve Case, Replace and Replace All, and both walk the same search history with Up and
Down. In both, F6 (Back to Editor) or a click in the text returns the keys to the text with the find kept, F3 /
Shift+F3 step its matches from there, and Escape closes it. Terminals do not deliver Ctrl+H (it arrives as Backspace) or Ctrl+Alt+Shift+J, so the terminal does not offer
the VS Code keymap's Ctrl+H nor IntelliJ's Select All Matches chord: there the chevron, Tab and F10 → Find do. The replacement text,
pattern, options and captured document version live in the shared session, so the GUI's box and the terminal's
prompt show the same state; each replace is one undo step on the draft and never writes a file.

The explorer also creates: **New File in Explorer…** and **New Folder in Explorer…** sit in an explorer row's
right-click menu and in File → New, and name what to create in the highlighted folder through the terminal's prompt
(the GUI uses its own dialog with the same shared rules and words). A created file opens as that file — its own draft,
undo history and Save — and is selected in the explorer; a created folder shows open at once. Names another entry
takes, missing folders, paths outside the project and folders whose permissions refuse new entries are refused with
their reason before anything is written.

Both adapters’ explorer menus copy names and full/project-relative paths, and offer saved-byte **Copy File / Folder**
and **Paste File / Folder…** (Ctrl+C / Ctrl+V in the explorer). Paste asks for a name, never overwrites, and keeps
unsaved drafts unchanged; background copies can be cancelled. Linux desktop file-manager copying uses `wl-copy`
on Wayland or `xclip` on X11; tree Paste remains available without them. OSC 52 carries text only, and native macOS
file clipboard is unsupported. **Show File / Folder Git History** opens the shared Diff history, following file
renames or constraining history and comparisons to the selected folder. See the [copy rules](code/tui.md).

**Rename in Explorer…** and **Move in Explorer…** sit in the same menus and act on the highlighted file or folder: the
prompt starts with its current name (Rename) or its folder (Move, project-relative; empty is the root). A taken name, a
folder moved into itself, a document whose save is running or unconfirmed and an undecided recovered draft are refused
with their reason. The move never replaces another entry; open tabs, unsaved drafts with their undo history, Back and
Forward, bookmarks and the explorer follow it, and Save then writes the file at its new path. References to the entry in
other files are not changed. There is no default shortcut; the menus are the route in both adapters.

**Delete** while the file tree is focused opens the same confirmation as **Delete in Explorer…**.
It moves the highlighted file or folder to the freedesktop trash of its file system (the home
trash, or the mount's own `.Trash` folder), after a confirmation that says what goes and how many open tabs close.
A trash folder another user owns or may change is never used. **Restore Last Deleted Entry** puts this session's
latest deletion back without replacing anything, and only the entry it moved, never something put in its place in the
trash (the desktop's trash can restore it too). **Delete Permanently in Explorer…** is a separate command and
confirmation. Where no trash can be used (another platform, a file system without one) Delete says so and removes nothing. A document with unsaved changes,
a running or unconfirmed save, or an undecided recovered draft refuses both, so unsaved work is never deleted with its
file, and deleted work is not offered back by draft recovery.

Lenz Code’s **File → Compare → Compare with Saved** command and Ctrl+Shift+D open the same in-window saved/current comparison
in both adapters. The current side shares the ordinary buffer/history; the saved side is immutable.
See the [Lenz Code controls](code/tui.md) and [focused verification limits](research/code-saved-comparison.md).

![The terminal Diff showing a repository: sources, commit log with branch graph, changed files and the side-by-side comparison](images/tui-repository.png)

`lenz diff --tui` (installed as `lenz-diff-tui`) is the terminal adapter over the same shared core as the GUI (`lenz diff`): comparison, editing, merge, repository and pull request, image, annotation and search behavior all live in `crates/app`. This page lists the terminal's controls, where it differs from the GUI and its capability limits. Command-line usage, settings and the feature overview are in the [README](../README.md).

Build it on its own to keep the GPU and windowing dependencies out of the binary:

```sh
cargo build --locked --release -p lenz-tui
./target/release/lenz-tui main...HEAD
./target/release/lenz-tui log --follow src/main.rs
./target/release/lenz-tui merge
```

`lenz diff --tui` needs an interactive terminal and takes the same arguments as `lenz diff`, including `--about`. Started outside a repository, plain `lenz diff --tui` offers Compare Files (F1), Compare Folders (F2) and Open Repository (F3). **New Comparison…** in ☰ or F10 opens the same chooser inside an existing comparison and creates an independent view, keeping the original drafts. Tab switches the two paths; Ctrl+Space completes one. Path fields support Ctrl+A, caret/word movement and deletion, and bracketed paste. The `log`, `show`, `merge` and `pr` subcommands first show the shared repository chooser: type a path (Tab completes folders, `~` is home) or pick a recent repository with the arrows or a click, Enter opens it and Esc quits. The GUI has the same chooser plus **Browse…**, which a terminal cannot offer. The chooser has no command menu; **Report last error** is in the menus once a repository opens, and `lenz diff --tui report --last` works anywhere.

## Keyboard and mouse basics

- **Command palette:** `:` or F10 opens it (the toolbar's `⋯` too). It lists every command from the shared catalog, filtered as you type, with its group and shortcut in right-aligned columns and, when the command cannot run, the reason (a reason too long for the row takes the columns' place). Enter or a click runs a row, Esc closes, F2 explains the selected row. In the Files, Sources and History lists `:` is search text, so use F10 there.
- **Toolbar:** click a control, or press Alt-F10 and use the arrows, Home/End and Enter. `?` sits at the right end, as in the GUI. On a terminal too narrow for every button, the ones that do not fit fold into `⋯`, whose last row opens the palette; otherwise there is no `⋯`, and clicking **F10 commands** in the bottom bar opens the palette (the GUI's **Commands**). Ordinary comparisons hide the Undo/Redo/Save controls even with a dirty draft; they stay in the palette and keep their shortcuts.
- **Help and details:** `?` or F1 opens a wrapped, scrollable shortcut table for the current view. F2 opens the full status message, or the explanation of the selected command, in a scrollable Details dialog; Esc, Enter or F2 closes it and returns to the menu it came from. Merge and Version Picker recovery questions are explained there too.
- **Panes:** Tab/Shift-Tab (or F6) cycle through the visible sources, log, files, comparison sides and search results; hidden panes are skipped. Clicking a pane focuses it. Arrows and Page/Home/End act on the focused pane, and the mouse wheel on the pane under the pointer. Pane dividers drag with the left button; **Reset pane sizes** in the palette restores the default layout.
- **Horizontal scrolling:** in Shared, Aligned and Padded, both Sides of a comparison move sideways together (to the end of the wider one); in Independent each keeps its own position, as do the three Merge View panes. Use the horizontal wheel, Shift-wheel or Ctrl-Alt-Left/Right. Emulators differ in how they deliver horizontal wheel events, so the keys are the reliable route.
- **Context actions:** right click, or Shift-F10 for the focused pane, opens actions for the text, file or commit under the pointer: a right click opens the menu at the pointer, Shift-F10 in the middle of the terminal. Text menus list only what applies there (Copy, Fold/Unfold, Move change, Open in editor, blame, and in the Markdown Preview Show in source); **All commands…** opens the palette.
- **Modals:** menus, dialogs and prompts consume all input before the panes below them. Quit (Ctrl-Q) and F8/Shift-F8 are the global exceptions.
- **Lists:** in Files and Commits, typing or Ctrl-F starts a literal, case-insensitive search of that list (file paths; commit subject, author, email and hash in the loaded history). Every row stays visible, matches are highlighted, and Up/Down or F3/Shift-F3 step the candidate without changing the comparison. Enter opens the candidate and keeps the query; Esc clears the search and restores the earlier position; Ctrl-A clears the query; Ctrl-C copies the candidate's path or hash. Plain letters, including `q`, `j`, `k` and `g`, are search text in these lists.
- **Quitting:** Ctrl-Q quits; `q` closes the current view in a comparison or merge.

## Text in searches and dialogs

Reader and Diff search fields, command filters, path/name prompts and comparison/repository choosers share single-line editing. Left/Right move by grapheme, Ctrl/Alt-Left/Right move by word, and Home/End move to the input's ends. Add Shift to select a range; Ctrl-A selects all. Ctrl-C copies the selection and Ctrl-X cuts it. Backspace/Delete remove a selection or character; Ctrl/Alt-Backspace/Delete remove a word. Reader prompts and Git revision/name prompts take the first pasted line. Other Diff query fields turn line breaks and tabs into spaces.

In a GUI, Ctrl-V (Cmd-V on macOS) pastes from the system clipboard. In a terminal, use the emulator's Paste command, usually Ctrl-Shift-V, which delivers a bracketed paste event. Copy/cut use OSC 52 and require the emulator to allow clipboard writes. Modified motions require a terminal that reports those keys. Popup fields do not implement document undo, Vim operators or multiple cursors.

GUI search and popup fields also accept native text input and input-method composition. Preedit text stays separate from the query until committed. Escape cancels composition; a subsequent Escape dismisses the field or popup. Clicking text places the caret and Shift-click extends the selection; dragging selects from where the press started, a double click selects the word and a triple click the whole field. Terminal fields take no pointer input; the keys above select and edit them. Printable Option-key characters are accepted where the key is not already a documented field shortcut; for example, Find keeps Alt+C/W/R for its options and Alt+A for Replace All. A terminal receives the text committed by its emulator's input method.

Up/Down and PageUp/PageDown still navigate picker results; Tab switches fields or search scope. Alt-Home/End select the first/last result where the picker supports those jumps. In Reader's branch picker, Alt-Enter opens the selected row's actions, including Open in New Window. F6 forgets a highlighted recent item/bookmark or resets a highlighted keybinding, while Delete edits a nonempty filter. Escape cancels and Enter confirms the active dialog.

## Comparison controls

| Operation | Terminal control |
| --- | --- |
| Command palette / focus toolbar | `:` or F10 / Alt-F10 |
| Files / Branches / History / Focus | Alt-1 / Alt-2 / Alt-3 / Alt-0; Esc leaves Focus |
| Back / Forward (repository views) | Alt-Left / Alt-Right, ◀ ▶ |
| Changes / files | n/p or F7/Shift-F7; [ / ] |
| Scroll / focused pane | Arrows, j/k, PageUp/PageDown, Home/End; Tab/Shift-Tab |
| Context / fold / unfold | z / x / X; click a folded row |
| Scroll / whitespace / highlight / case modes | s / w / h / i |
| File finder / go to position | f or Ctrl-P (`name:line[:column]`); g (`line:column` or `line,column`; bad input is reported) |
| Find / next / previous | / or Ctrl-F; F3 / Shift-F3; Alt-C / Alt-W / Alt-R match case, whole word, regular expression (shown as `[Aa W .*]`; a bad expression shows its reason) |
| Find across the Change Set | Ctrl-Shift-F searches both sides; Alt-O limits to changed lines; Alt-C / Alt-W / Alt-R as in find; Enter searches |
| Select / copy | Click or drag, double click for the word, triple click for its syntax group (the line without a grammar), Shift-arrows, Ctrl-A; y or Ctrl-Shift-C |
| Apply left/right / undo / redo | Alt-Shift-Left/Right; Ctrl-Z; Ctrl-Y or Ctrl-Shift-Z |
| Save | Ctrl-S (in the Sources pane of a repository view Ctrl-S toggles the sidebar; use the toolbar or palette) |
| Applied history / selective undo | A; choose a record and Enter, or click it |
| Blame / commit details | b / B; click an annotation |
| Sticky scroll | command menu “View: Sticky Scroll”, `[view] sticky_scroll` in settings; click a pinned line to jump |
| Editor / default application / reload | o / O / F5 |
| Independent views | F8 / Shift-F8 switch; q closes the current view |

`lenz diff --tui --about` and **About Lenz** (in ☰ and the palette) show the shared application information. Terminals that support it show the logo as pixels: kitty graphics in kitty and Ghostty, Sixel in foot (detected from `TERM=foot*` or its Linux launcher ancestry), both outside tmux and GNU screen. Other terminals draw a precomputed 24×12 cell logo. `LENZ_IMAGES=cells|kitty|sixel` overrides detection; Sixel applies to About only. The artwork is loaded while About is visible and released when it closes. Esc, Enter or **Close** dismisses it, and the arrows, Page keys and Home/End scroll it at small sizes.

### Editing and saving

Apply, hunk revert, Undo and Redo change a pending draft; **Save changes** writes it. **Discard unsaved changes** reloads the file from disk and restores the last saved history. Drafts survive switching files and refreshing the same comparison. Quitting or changing comparison with drafts focuses an unsaved file and asks you to save or discard first; quitting again right away (Ctrl-Q twice) closes without saving, and any other key keeps the view. Applied changes stay marked Applied or Undone, including after a repository refresh removes a fully applied file from Git's diff. A record can be undone on its own unless a later overlapping edit requires a global Undo, which the Details dialog explains. One-line changes have no folding control. In the Merge View, **Reopen conflict** resets one resolution.

**Revert current hunk** copies the left version into the right working-tree side. **Discard working-tree changes** is a separate confirmed Git action that restores the indexed bytes and mode, keeps staged changes, handles tracked deletions, binary files and symlinks, and offers **Undo Git discard**. Save or discard the file's draft first. It refuses if the file or index changed after you confirmed, and does not apply to untracked files, submodules or conflicts. Undo is kept for at most 64 records and 64 MiB of original bytes; a larger file is refused.

Writes use the same snapshots, encoding and line-ending preservation, read-only rules and external-change guard as the GUI. If Save finds the file changed on disk, nothing is written and the draft stays available. Files under the system temporary directory are read-only for two-way Apply.

### Images

Images draw as colored half-block cells. An SVG adds **Source** to the header's modes: its line diff, with find, copy and the diff options, since a rendering shows no script, link or text; a click on another mode returns to the rendering. `m` cycles the modes; `0` fits and `1` shows 1:1; `+`/`-` zoom; arrows pan; `,` / `.` change the opacity or Swipe split; `n`/`p` step through changed regions. Every image command, including copying paths and opening the original externally, is also in the palette.

### Archives

A changed zip or tarball appears in Files as a folder (`bundle.zip/src`) of its changed files, collapsed at first with its file count. They are read-only, and Show file history follows the archive. The GUI behaves the same way; the [README](../README.md#editing-and-saving) lists the formats and limits.

Folder headings in Files collapse and expand: click the ▾/▸ arrow (the heading's first two cells), or use the keys. Up/Down walk files and headings; on a heading the **Folder Summary** shows in the diff area, Left collapses it, Right expands it and Enter toggles it; Left on a file moves to its folder's heading. A click on a heading's name shows its summary too. Click the summary, or Esc out of Files, to give it the keyboard: Up/Down select a file, Enter or a click opens it, Left/Right collapse or expand the folder, and Esc returns to the file behind it. The palette lists the same folder commands as the GUI.

### Markdown Preview

**Source | Inline | Side by side** sit in the pane header of eligible Markdown comparisons and in the palette; the [Markdown Preview guide](markdown.md) covers what is rendered and the source-fidelity rules. Terminal specifics:

- Styling uses terminal attributes. Inline is one full-width pane (also below 70 columns) with removed words struck in red, inserted words green and underlined, whole old blocks struck, and a `▌` in the left margin of each changed block. Side by side marks changed words the same way without the strike, with the same `▌` beside each changed block. Prose and table cells wrap between words (a table row is as tall as its tallest cell); code scrolls horizontally. Task boxes are drawn as □ and ▣.
- A click on a removed word selects the old text; the arrow keys move a caret in the new text. Foldable callouts show ▸ or ▾ after the title and fold with a click or Enter; a callout containing a change starts open.
- Callouts, `==highlights==`, footnotes, properties and done tasks use theme colors and styles (see the guide). Links, inline code and tags use the reading colours every Markdown view shares: every link is underlined in the one link colour (an inserted word is underlined too, in green), and inline code and tags sit on a neutral chip.
- Local images are decoded in the background and drawn at most 20 rows tall: as real pixels through kitty graphics Unicode placeholders in kitty and Ghostty (not inside tmux), as half-block cells elsewhere. `LENZ_IMAGES=cells|kitty` overrides detection (`sixel` also selects cells here). A missing or unreadable image keeps its placeholder text.
- Lenz Code's terminal editor edits Markdown source with a preview beside it; see [its Markdown section](code/README.md#markdown).
- A line over 10,000 characters is cut there in every text pane, Merge View panes included, and ends with `… N more characters`, as in the GUI; sideways scrolling reaches that note, so a change past the cut still shows where it is.
- Three-way merge panes keep their plain rendering. PR conversations share the Markdown file parser and terminal text styles; the GUI also reuses its reading fonts and inline styling in a 30% wider column, formatted in the background. PR tables keep compact text separators and images remain linked placeholders; the timeline does not offer the Preview's image or callout controls. The PR wheel moves one row per notch; the GUI accumulates small trackpad movements instead of treating every event as three rows.

### Themes and icons

The terminal shares the GUI's themes and the [theme IDs, file format and precedence](themes.md). **Change theme** (☰ or the palette) opens a scrollable chooser. Follow system is the default and tracks Omarchy palettes live on Linux; elsewhere the terminal falls back to Darcula, because native terminal appearance is not detected. A manual choice persists until you choose Follow system again. `LENZ_THEME=system|<id>` overrides a launch (`LENZ_APPEARANCE=light|dark` is read only when `LENZ_THEME` is unset), and an explicit menu choice overrides both.

**Nerd Font icons** decorate files, folders, comparison and merge headers, repository headings and panel switches by default. `LENZ_ICONS=plain|nerd` or `[tools] icons = "plain"` in the settings file chooses at launch, and the ☰ toggle lasts for the current view. Both TUIs use the same glyph set. Configure a [Nerd Font Mono](https://www.nerdfonts.com/) in your terminal for single-cell glyphs, such as JetBrainsMono Nerd Font Mono. Lenz installs no fonts. Command menus keep full action names.

Pane borders use quiet theme colors and rounded corners, with accent headings for keyboard focus. Active toolbar controls and comparison headers use bold and underline as well as color. Existing theme choices apply to this styling in both light and dark appearances.

File icons share the GUI reader's file-type mapping and colors; names and Git status badges retain their existing colors. `NO_COLOR` disables all terminal colors, including syntax and diff highlighting. For a colored launch, use `env -u NO_COLOR lenz-tui` (or the staged `lenz diff --tui`).

## Repository and pull request controls

The commit list appears before the sidebar finishes loading. Very long histories load in steps of about 50,000 commits beyond the furthest visible row; scrolling toward the end, End, a commit search, a log filter or a branch comparison loads more. While paused, the log title reads, for example, "74160+ commits, more as you scroll", and the GUI shows the same wording.

The sidebar first reads 20 local branches, keeping the current branch first. Remote branches and open pull requests also arrive in batches of about 20; a `+` after a section's count and **Load more…** indicate more are available. Branch and remote filters search the whole local inventory in the background; PR filtering covers loaded requests, with **Load more pull requests…** still available. Worktree status and the remaining repository details finish independently of the first comparison. Local refresh keeps the requested branch coverage and cached PR list. GitHub listing and PR fetching use separate workers from local navigation.

Selecting or refreshing a PR in the repository view shows a persistent **Loading pull request…** message, including its number when supplied, until it completes or fails. The previous comparison stays usable; choosing another comparison cancels the loading state and ignores the obsolete result.

- **Panes:** Ctrl-R shows or hides the picker. In the Sources pane Ctrl-S and Ctrl-L toggle the sidebar and the log. Sources are Local Changes, staged, branches, remotes, tags, stashes, worktrees and pull requests; arrows and Enter select, `/` filters, `c` shows the selected branch's changes since its base and `C` compares its tip with the current branch's, Ctrl-T switches a shown pair between since-base and tips (as the GUI's Ctrl/Cmd+T; a typed `t` in the log searches it), `a`/`b` show all or current-branch history, `s` shows staged changes, and `o` opens a worktree as an independent view. A right-click (or Shift-F10) on a branch lists Checkout, New Branch from Here…, Show Branch Changes, Compare with Branch… (a filterable branch list) and Compare with Current; the palette's Change Base… picks the base from the same list; on a tag, Checkout; on another worktree, Compare with Working Tree and Open in New Window. The checkout dialog takes `s` (Smart Checkout), `f` then `y` (Force Checkout) and Esc; the New Branch prompt's Tab turns Check out on or off.
- **Files:** the commit's files stay listed beside the comparison, grouped by directory and marked with their Git status; selecting a commit replaces the list. Alt-1 toggles the pane, and narrow terminals use the file finder instead.
- **Log:** Shift-arrows select a range and Ctrl-arrows pick two commits. Home/End jump to the first and last row. Type to find a commit without changing the comparison, then Enter to open it. History filters, file history, merge-parent selection, staged changes, writing the commit graph and copying commit details or repository URLs are in the palette and the context menus.
- **Palette aliases:** typed aliases such as `follow`, `graph`, `compare-selected`, `show-in-graph`, `worktree`, `pr`, `open-url` and `refresh-repository` run the matching repository command. Refresh reloads local metadata and history, keeping filters and selection; it never fetches pull requests.
- **Pull requests:** `P` opens a number or URL and `r` refreshes. A PR opens in Focus on its **Conversation** tab: the header, description, comments and reviews as cards in time order, review threads with GitHub's code context (resolved and outdated ones folded), and Reviewers, Checks and Labels beside the timeline (a line under the header when narrow). **Commits** lists the PR's commits, and a hash opens Files changed for that commit alone. **Files changed** is the diff. Click a thread's `path:line ↗` to jump there, `▸` to unfold, a link to open it; right click a card to copy its comment or link. `d` toggles Conversation, Tab/Shift-Tab or `1`/`2`/`3` switch tabs, and Esc returns to Files changed. `v` toggles the local Viewed mark, `t`/`T` show current or outdated threads for the file, and `h` checks the remote head (also on focus). Viewed marks are local; Lenz never submits reviews or comments. GitHub workflows need `gh` authentication and network access. A superseded request stops between API pages, but a running `gh` call is not killed and has no timeout. Fetched `refs/lenz/pr/*` refs are removed when the session closes.

### Overview and Focus

Both frontends share the **Overview** (Branches, History, Files and the diff) and **Focus** (Files and the diff) through the shared layout. Focus hides Branches and History; Alt-2 and Alt-3 are refused there with their reason. A window without a repository has no Overview, and Alt-0 there says why. Enter or a double click on a file in Files enters Focus.

- **Toolbar:** it starts with ☰, then **Focus** in the Overview or **Overview** in Focus, then ◀ ▶. Both views share **⚙** (Layout Split | Unified, whitespace, highlighting, scrolling, context, case, blame); Focus adds **≡ Unchanged** and **?**. A PR's **Conversation | Commits | Files changed** tabs sit in the middle and give way to the Markdown modes when the header is too narrow. The pane header carries **Source | Inline | Side by side** for Markdown and **2-up | Swipe | Onion skin | Difference** for images, plus **Source** for an SVG.
- **Selection Title:** the name of what is compared (`main ~ feature/x`, `v0.1.0 (a1b2c3d)`) leads the diff title line and the History header. The terminal has no window title to carry it.
- **Unified:** one full-width column (deleted rows, then inserted, unchanged once). Selection and copy work on the Side of the row under the pointer, one horizontal scroll covers both Sides, and editing is refused with "Switch to Split to edit". Images and the Preview keep their own layouts.
- **Commit message:** in Focus, the file tree and diff sit above a full-width bottom panel showing the commit's subject, author, date, hash and body. A range lists its newest 200 commits, each opening on a click. The panel takes at most a third of the available height. **Commit** in the bottom bar or **Show / hide commit message** in the palette hides or restores the whole panel; clicking its first line also hides it. It stays available when Files is hidden. Down on the last file gives the panel the keyboard: Up/Down walk a range or scroll one message, Enter or Space opens the commit, Esc or moving past an end returns to Files (or the diff if Files is hidden), Ctrl-C copies the message. The GUI also selects text by dragging; the terminal leaves text selection to the emulator. Working tree, index and pull requests show none. Very small terminals omit the panel until there is room.

## Merge, Conflict List and Version Picker

![The terminal Diff's Merge View with Ours, Result and Theirs panes](images/tui-merge.png)

The Merge View's toolbar matches the GUI's: ☰, ↑ ↓ changes, ⇡ ⇣ unresolved conflicts, ↶ Undo, ↷ Redo, ⤓ Save, Done/Cancel and `⋯`. The Version Picker uses the same icons plus Mark resolved and its **Take ‹version›** buttons. The Conflict List adds **File actions ▾** and **Copy command ▾** (continuation and submodule commands; a submodule path is quoted for POSIX shells and fish, and one with control characters gets no command to copy). The GUI shows those buttons in the page rather than the toolbar.

| Operation | Terminal control |
| --- | --- |
| Take Ours / Theirs / Both / Base / Reopen | `1` / `2` / `3` / `4` / `5`; right click or Shift-F10 lists the choices for the change under the pointer |
| Apply non-conflicting / resolve simple | `a` / `m` |
| Changes / unresolved conflicts / files | n/p / N/P / [ / ] |
| Base or Result / whitespace / scroll mode | `b` / `w` / `s` (Shared or Padded) |
| Find / focus panes | `/`, F3, Alt-C / Alt-W / Alt-R; Tab, Shift-Tab (including a visible conflict-file list) |
| Undo / redo / start over | Ctrl-Z / Ctrl-Y / Ctrl-Shift-R |
| Save / finish / cancel or dismiss / close | Ctrl-S / Ctrl-Enter / Esc / `q` |
| Reload a changed file | `r` |
| Conflict List: stage saved output / reopen / open a closed merge | `M` / `R` / `o`; Ctrl-R returns to the repository, `c`/`C` copy continuation or submodule commands |
| Palette / nested comparison commands | F10 or `:` / F4 |

Finishing with unresolved conflicts, cancelling with unsaved changes and staging a file with conflict markers need the same repeated confirmation as the GUI. A write over a file changed on disk is refused until you confirm the overwrite or reload with `r`. Rows in the Conflict List reflect dirty and saved state immediately.

In the Version Picker the digit keys take a complete version, including a deletion, binary bytes, a symlink or an executable mode. `b` compares Base in a four-file merge, and `m` allows Merge anyway for large text. Its comparison preview keeps the conflict-file list beside the text and offers the ordinary text and image controls, with F4 opening its full command palette; image 1:1 is `!` because digits select versions. Mergetool exit codes are 0 finished, 1 cancelled and 2 error.

## Differences from the GUI

Both adapters build their menus, labels, availability and disabled reasons from the shared catalog (`crates/app/src/catalog.rs`). Equivalent operations and outcomes are available in both; layouts and shortcuts differ.

- The command palette opens with `:` or F10 instead of Ctrl/Cmd+Shift+P; `f` opens the file finder and Alt-0 is Focus.
- **Diff options…** opens the ⚙ menu, or the palette's Diff group when the button has folded into `⋯`.
- Alt-Left/Right outside a repository only says that Back and Forward work in repository views.
- Lenz Code on macOS with macOS Word Motion on: Option+Left/Right move by word in the text when the emulator sends Option as Alt (Esc-prefixed
  arrows); Terminal.app's default Esc b / Esc f arrive as Alt+B / Alt+F instead. Option+Shift+Left/Right keep moving the
  tab, so select by word with Ctrl+Shift+Left/Right, and Back/Forward stay in the menus there. Cmd+arrows do not reach a
  terminal, so Search Everywhere's query has no to-the-ends key (Ctrl+A clears it).
- Lenz Code's AI features: a canvas has one font, no rounded cards and no outlines around values here, and nothing shows the
  pointer over a stop or a control; a Walkthrough has no circles and no dotted lines, and its open note stands at the pane's
  foot where there is no room beside the code ([AI features](#ai-features)).
- The Version Picker's **Take ‹version›** buttons and the Conflict List's **File actions ▾** are toolbar items.
- Terminal text selection and Linux primary selection belong to the emulator. Clipboard copy uses OSC 52 and needs terminal support; it transports exact text, and source control characters are drawn visibly.
- Images are limited to cell geometry and colors, except where kitty graphics or Sixel apply as described above.
- The emulator may intercept some modifier keys; the command menus offer an equivalent for every control. Dragging needs an emulator that forwards mouse press, motion and release events.
- Each text pane (each Side, the unified pane, each Merge View pane and the Markdown preview) has a one-column
  scrollbar at its right edge: a `│` track, the thumb in the thumb colour, and `━` marks. It works as the window's:
  drag the thumb to scroll, click the track to page one screen toward the click, click a mark to make its Change Block
  current or go to its find match; the wheel over the column scrolls the pane. Marks are one per cell, the most
  important winning: an unresolved conflict, the current Change Block, a find match, then the other Change Blocks in
  their inserted, deleted and modified colours. Each Side marks its own find matches (Unified both). A merge pane's
  column is its last text column, beside the border it keeps; the preview's has a thumb and track without marks. A
  pane whose text would be narrower than 12 columns drops the column before any text.

## Architecture

Shared core modules own semantic commands, availability, placement and navigation, write safety, compact undo and history, merge, Version Picker and conflict decisions, repository selection, filters and PR state, image controls, and streamed search and blame. Frontends own layout, input handling, textures or cells, and platform effects. Each binary creates its own sessions; parity comes from the shared implementation, and separate GUI and TUI processes do not synchronize live state.

Repository workflows run through `RepositorySession` in both frontends: opening, background work (sidebar inventory, pull request list, log batches, picked comparisons, a followed file), log movement and clicks, sidebar sources, the log filter, branch compare, file history, refresh, pull requests, the commit-graph write, pane toggles and focus, and the log context menu. Each adapter keeps its own layout state: scroll positions and visible rows, the filter's editing mode and log search. A sidebar row's menu (checkout, new branch, worktree comparison) and a commit's context menu offer the same commands in both, including Open in New Window (a new window in the GUI, an independent view in the terminal) and Compare with Branch…. The terminal reaches Open on GitHub through the `open-url` command.

Performance rules for the terminal: shared decoded data goes through `Arc`; a comparison is read once; only visible cells and syntax are painted; image pixels are computed for the viewport; superseded queued loads and results are discarded; a two-second fallback keeps pathological diffs usable as plain text while their work finishes; and a superseded history stream stops its Git child. One decoded comparison is retained per independent view and released when the view closes. Idle terminals wait for input with no periodic redraw, and pending background work uses an inbox poll. A single Crossterm event stream owns input and shares its wait with theme updates. See the [benchmark guide](benchmarking.md) and [performance overview](performance.md).

## Verification and capability limits

Core tests cover behavior and exact file bytes. Real GPUI `TestWindow` and Ratatui event and render tests cover each adapter's controls and presentation, and owned pseudo-terminal tests cover byte feedback, resize, repository and merge workflows, and raw-mode restoration. The adapters replay the same document, disk and history expectations for text and merge cases, including seeded generated sequences (`LENZ_FLOW_SEED=<n>` reproduces a failure), modal checks at normal, narrow and tiny sizes, and pending-work checks for cancellation, late results, switching, reloading, resizing and a shrinking file list with a retained draft. Run the full set with:

```sh
scripts/ci-local.sh
cargo test -p lenz --features gui-test gui_
python3 scripts/check-user-flows.py --rounds 3
```

`check-user-flows.py` can also drive the release binaries natively (`--gui-app`, `--tui-app`, `--xvfb`); that needs Linux, Xvfb, ImageMagick and Tesseract. Screenshots are evidence for visual inspection, not pixel assertions, and repeating registered tests is not exhaustive state exploration.

Limits to be aware of:

- Linux is the validation platform. Native display latency, macOS execution and live GitHub timing are unverified; offline PR fixtures cover review states and controls.
- Tests and shared behavior reduce drift between the adapters but cannot guarantee that every rendering or input bug is absent.
- New behavior must be usable and verified in both adapters, and performance-sensitive changes need equivalent release workloads compared before and after.

Both adapters offer **Report last error** in their command menus, even before a comparison is ready (the repository chooser has no menu). `lenz diff --tui report --last` also works outside Git without an interactive terminal, and `--print` prints the report path and issue-draft link. On a panic the terminal restores mouse, paste, focus and raw/alternate-screen modes before diagnostics print. See [crash reporting](crash-reporting.md).

PostgreSQL metadata uses the shared SQL menu's Configure / Connect / Refresh / Disconnect actions.
Configure asks for a libpq service name and does not connect. The status bar and SQL Dialect details
show snapshot age or failure; explicit snapshots feed completion/type documentation/parameter help.
See [metadata setup and limits](code/providers.md#postgresql-metadata-snapshots).
DuckDB uses the same metadata controls, with an absolute local file path in Configure. Its file is
attached read-only only after explicit Connect/Refresh, with extension/network access disabled.
File changes invalidate snapshots. See [DuckDB setup and limits](code/providers.md#duckdb-metadata-snapshots).

Lenz Code's change letters open **Inspect Marked Change** on click; Alt+Shift+C and the Git command
menu inspect the caret's settled block. The prior-content popup names HEAD/last-save/new-file baseline;
`d` shows its read-only snapshot beside the shared editable draft, `r` reverts one block, and Esc closes.
It takes input immediately, including before the next draw. Revert is undoable and writes only through
Save; the Git index stays unchanged. Obsolete coordinates/HEAD changes are refused. A 64 KiB preview
and 4 MiB revert-text limit keep large blocks bounded. The captured comparison baseline remains fixed
until closed. Native physical-terminal input and platform rendering remain subject to the capability
limits above.

Lenz Code's collapsed **Logs** control opens the same bounded session activity in GUI and TUI: SQL
metadata progress/failures and application notices, with Copy/Clear/Hide and independent scrolling.
DuckDB metadata also accepts local SQLite files through its installed SQLite extension; see
[metadata setup](code/providers.md#duckdb-metadata-snapshots).
