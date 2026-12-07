# Lenz next beta (draft)

Draft release notes for the first release with Lenz SQL. Rename this file to the version when it is tagged.

This release adds **Lenz SQL**, a database console with a desktop window and a terminal app over one shared core,
running SQL from Lenz Code's editor against SQLite, DuckDB, PostgreSQL and Redshift. See the
[Lenz SQL guide](../sql.md) and the [terminal guide](../tui.md).

- **`lenz sql` is a reserved selector.** `lenz sql [file.sql]` starts Lenz SQL and `lenz sql --tui` its terminal
  app, as `lenz diff` does for Lenz Diff. A file or folder named `sql` now needs a path: `lenz ./sql`. The
  packages add `lenz-sql` and `lenz-sql-tui`; keep all seven executables together.
- **Connections** are added, edited and deleted in a form (F7) and kept in `connections.toml`, keeping its comments
  and order. Passwords go to the OS keyring or a `secrets.toml` readable by you only, never into the list; TLS
  defaults to verify-full.
- **Read-only by default**, enforced by the database: SQLite and DuckDB open their files read-only, PostgreSQL and
  Redshift run each statement in a `READ ONLY` transaction. **Allow Writes** opens one explicit transaction until
  Commit or Rollback; a **Production** connection asks for its name first.
- **Consoles** are `.sql` files in Lenz Code's editor, with a run gutter (▶ per statement, then its outcome) and
  completion from the connection's schema. The **Database panel** lists connections, their consoles and their
  schema.
- **Results**: a table of 500-row pages (bounded at 200,000 rows or 64 MiB) with sort, filter, a value viewer,
  rectangle selection and tab-separated copy; bar, line, scatter and histogram charts; export to CSV, TSV, JSON or
  JSON Lines, including the whole result read again; per-connection query history without values.
- **Schema compare** writes two schemas (or a schema and a folder of `.sql` files) as normalized DDL and opens Lenz
  Diff on them.
- **Lenz Code**: its explorer now runs on a tree component shared with Lenz SQL's panel, with no change in
  behaviour.

## Known limits

- **Redshift is untested**: it is built from AWS's documentation and tested only against PostgreSQL standing in for
  it. Read-only transactions, cancel and terminate, cursors, the `SVV_*` views, TLS against AWS certificates and
  types such as SUPER and GEOMETRY have not been tried on a cluster. IAM sign-in is not supported.
- **DuckDB** needs your own `duckdb` CLI (on `PATH` or set in the editor settings). Stop restarts the CLI, which
  discards temporary tables, settings and an open transaction; the notice says so.
- **macOS** is unverified natively, including the Keychain.
- **Windows**: `secrets.toml` is not limited to your user, the Credential Manager and DuckDB's Stop have not been
  run, and the `duckdb` CLI may open a console window.
- One result per connection stays fetchable; running another statement closes the earlier one's cursor.
- Quitting, Read-Only, or a Reload that changed the connection rolls back an open write transaction without asking.
- Schema compare leaves out SQLite triggers, DuckDB macro defaults and Redshift's constraints, keys, encodings and
  function bodies. The Database panel shows no indexes or constraints and cannot rename or delete a console.
- The terminal reports Ctrl+Enter only where the terminal sends modified keys, and some terminals do not send
  Shift+F9; F9 and the F7 menu always work. Terminal charts are braille lines and half-block bars.
- Lenz SQL's executables are larger than Lenz Code's by the TLS, async runtime, PostgreSQL client and keyring code
  and Lenz SQL's own core; see Validation.

## Validation

Validated on Linux on the Lenz SQL branch before tagging; repeat on the release commit. The local CI gate passes
(clippy, panic-site checks, workspace, GUI adapter, terminal and parity tests, release builds), and so do the
PostgreSQL tests against disposable `postgres:18-alpine` containers and the DuckDB tests against the v2.0.0 CLI.
Measurements (see the [release validation notes](../optimization-notebook.md#lenz-sql-release-validation--2026-12-07)):

- Lenz SQL in the terminal shows a 200,000-row table's first page 2.1–2.5 ms after F9 on SQLite, 7.9–8.8 ms on
  DuckDB and 12.2–17.1 ms on a local PostgreSQL; holds all 200,000 rows in 84–90 MiB; stops a query in 0.9, 8.7
  and 2.4 ms median over about 700 Run/Stop cycles each, RSS growing less than 0.5 MiB; and idles at no CPU. The
  GUI idles at 2–3 CPU ticks per 10 s and 242–246 MiB.
- Lenz Code and Lenz Diff against `main`: launch, editing, terminal input and memory within the run-to-run spread;
  the Diff GUI's RSS after launch is 1.4 MiB higher in every pair, all of it the executable's own resident pages
  (its anonymous memory is unchanged).
- Stripped executables: `lenz-sql` 107.8 MB and `lenz-sql-tui` 80.1 MB (10% and 15% above Lenz Code's);
  `lenz-code` +459 KB and `lenz-code-tui` +557 KB against `main`; Lenz Diff +4 KB.

Unverified: native macOS, Windows (the zip is built by the release workflow and has not been run with Lenz SQL),
Redshift on a live cluster, and the keyring outside Linux's Secret Service. Keep all seven executables together.
Verify the matching `.sha256` sidecar before installation.
