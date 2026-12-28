# Ruby's debug gem over DAP: feasibility for Lenz Code's debugger (2026-12-18)

Question: can Lenz drive a Rails app through Ruby's `debug` gem (`rdbg`) as a plain Debug Adapter Protocol client,
with no editor extension in between, and what must the client handle?

Answer: yes. The gem serves DAP itself on a Unix socket. A client written to the protocol, plus the three behaviours
below that the protocol does not say, ran every check in 10 of 10 repeated runs against a Rails 8.1 app. Lenz's client
is `crates/debug-core` (wire, connection, session state); `tests/rdbg.rs` there drives the real gem
(`LENZ_RDBG_TESTS=1`).

## Setup

- Ruby 3.3.6 (x86_64-linux), `debug` 1.12.0 from the app's bundle (1.9.2, Ruby 3.3's bundled gem, for `debug-core`'s
  own test), Rails 8.1.4.1, Puma 8.2.0 in single mode, Bootsnap 1.27, SQLite. A disposable app from `rails new` with a
  `Post` scaffold, in a session scratch folder with a private gem home. Linux container, 4 cores, shared with builds.
- Launch: `bundle exec rdbg --open --sock-path=<private>.sock -c -- bin/rails server -p <port>`, `DISABLE_SPRING=1`.
- The probe scripts are beside this note in [`ruby-debugger/`](ruby-debugger/): `dap_probe.rb` (44 checks over one
  session) and `handshake.rb` (connection timing). Raw message logs, per-run results and the debuggee logs are kept
  locally in `perf-results/ruby-debugger-probe/`.

## What works (10 runs, 44 of 44 checks each)

Request round trips are sub-millisecond except where Ruby does work (medians of 10 runs):

| Step | Median | Max |
| --- | --- | --- |
| socket appears after spawn | 425 ms | 447 ms |
| `initialize` (18 capabilities) | 11.4 ms | 13.3 ms |
| Rails answers after `configurationDone` (first `/up`) | 761 ms | 836 ms |
| breakpoint stop after the request (first one loads the controller) | 167 ms | 188 ms |
| `stackTrace` 20 of 71 frames / the other 51 | 1.1 / 1.4 ms | 1.4 / 2.0 ms |
| `scopes`, `variables`, expanding `self` | 0.3, 0.5, 0.9 ms | 0.7, 0.6, 1.0 ms |
| `evaluate` (`count + 1`) / (`Post.first.title`, a query) | 0.5 / 9.3 ms | 0.7 / 10.7 ms |
| `completions` (`Post.fir` → 5 candidates) | 2.5 ms | 2.8 ms |
| `next`, `stepIn`, `stepOut`, `continue` acknowledged | ≤ 0.2 ms | 0.4 ms |
| `disconnect` with `terminateDebuggee`: process exit | 50 ms | 51 ms |

Also verified: conditional breakpoints (a false condition does not stop), logpoints (an `output` event
`LOGPOINT count=1`), exception breakpoints (`RuntimeError` filter: `stopped` with reason `exception`, then
`exceptionInfo`), `binding.break` in the code (`stopped`, reason `breakpoint`, “temporary bp”), `pause` while the
server is idle, thread names (`puma srv tp 001`…), setting a value through `evaluate` (`count = 42`; the gem has no
`setVariable`), the gem's own commands in the REPL (`,info`), and Zeitwerk reloading: after the controller was edited,
the breakpoint re-sent at its moved line verified at once and stopped there.

Capabilities the gem does not offer: `setVariable`, `restart`, `stepInTargets` (smart step into), data breakpoints.

## What the client must handle

1. **Stray console output before the first frame.** Connecting as soon as the socket exists raced the gem's start in
   2 of 10, then 2 of 10 again, then 5 of 20 runs: it wrote its console listing of the first line (`out [1, 4] in
   bin/rails`, with escape sequences) to the socket ahead of the DAP stream. A reader that fails on a line without
   `Content-Length` hangs the session (no answer to `initialize`). Two fixes were measured: connecting only after the
   gem prints `wait for debugger connection...` (10 of 10), and a reader that skips lines until a header (20 of 20
   answered, 5 of them after stray lines). Lenz does the second (`debug_core::wire`), so it needs no access to the
   program's output, which runs in a terminal tab. Lenz's own client then ran the whole Rails session 10 times
   (`LENZ_RDBG_RAILS_APP=… cargo test -p debug-core --test rdbg a_rails`): connect at once, stop at the controller's
   breakpoint, read `count`, evaluate, Resume, the request answers 200, Stop ends the server. 10 of 10 passed; 4 began
   with the 7 stray lines; the stop came 1.11–1.31 s after the launch, Rails' boot included.
2. **Breakpoints are pending until their file loads.** A breakpoint in a controller Rails has not required yet is
   answered `verified: false`; a `breakpoint` event (`reason: changed`, `verified: true`) follows when the file loads.
   Pending is shown as not yet set, not as an error.
3. **`loadedSource` floods.** Booting this small app sent 2,505 `loadedSource` events (576 KB) — 95% of the session's
   messages. Lenz's reader thread drops them, so the UI thread sees only what it shows.

Smaller findings: every value is expandable (an Integer has `#class`); Step Out (`finish`) stops on the method's
return with its value, not on the caller's next line as RubyMine's does; only 1 of the first 20 frames of a controller
stop is in the app (the rest are Rails), so a frame list wants library frames de-emphasized later.

## Lenz end to end

`ruby-debugger/drive_tui.py` drives the real `lenz-code-tui` binary in a pseudo-terminal against the same app with
keys only: Find File, Go to Line, Ctrl+F8 (the breakpoint drawn), Alt+Shift+F9 → Rails server, a request stopping at
line 7 with `count = 1` in the debug view and ➤ on the line, F6 (line 8, `greeting` now set), Alt+F8 `count + 41`
(`count + 41 = 42` in the status bar), F9 (the request answers 200), Ctrl+Shift+F2 (the server ends), Ctrl+Q. 12 of
12 steps passed in each of 3 runs, 13.4 s a run; with the inline values added (`count = Post.count  count = 1` on
line 6), 13 of 13 in each of 2 more. `ruby-debugger/drive_gui.sh` does the same with the desktop
`lenz-code` on a private Xvfb display (Mesa lavapipe) through real X key events, with a screenshot after each step:
the breakpoint, the stop with the variables and the folded frames, Step Over, `count + 41 = 42`, the request
answering 200 after F9, and the debug view after Stop all showed as expected. Its first runs found four faults, fixed before these: the terminal
runtime took every F8 for project tabs (Ctrl+F8 never arrived), Debug left the keys in the server's terminal tab, the
frames (64, nearly all Rails') pushed the variables out of a short panel, and an evaluation's answer appeared only in
the console below them.

## Puma cluster mode

With `puma -w 2` the gem follows the fork and a breakpoint stopped a request in a worker. But breakpoint changes
reached only some workers (a removed breakpoint still stopped the next request in the other worker; a breakpoint
re-sent after an edit never stopped), and `disconnect` left the master running (10 s, then killed). Rails' generated
`config/puma.rb` runs single mode in development, which is what the debugger supports; cluster mode is a documented
limit.

## Not covered

Native macOS; Docker or remote attach (TCP with path mapping); Ruby before 3.1 (the gem supports 2.7+, not tried);
apps on the older `ruby-debug-ide`/`debase` stack; Spring-preloaded commands (Lenz sets `DISABLE_SPRING=1`); Sidekiq and
other forked workers; very large variables (the client caps rows and text, see `debug_core::session`).
