# Optimization notebook

> Dated measurement reports and their raw evidence were retired from the tree before release; they remain in the private development history.

Evidence and decisions from the 2026-10-03 Linux performance work. Keep unsuccessful and superseded approaches here so a later platform, renderer or workload can justify another trial. Results are specific to the machine and measurement method; they are not universal performance claims.

## Lenz SQL: comparing two results — 2026-12-29

200,000 rows of 12 columns against as many in the reverse order with 4,000 changed; release build of `sql-core`, five runs each,
same container as the entry below. Raw output in the ignored `perf-results/`.

| Rows matched | Median (range) |
| --- | ---: |
| By itself: finds the key first | 271 (258–280) ms |
| By `id` | 237 (223–242) ms |
| By three columns | 276 (267–278) ms |
| As whole rows | 219 (211–221) ms |
| By `id`, differences under 0.5 left out | 240 (234–300) ms |

- **Kept: off the UI thread above 20,000 rows of both together.** Under that it is made at once, so a small one never shows as running.
- **Kept: the two results are shared, not copied.** A comparison adds 12 bytes a row. The cost: fetching more rows into a
  result while a comparison shares it copies those rows once.
- **Not measured:** native macOS and Windows.

## Lenz SQL: pivot tables — 2026-12-29

Computing a pivot beside charts of the same rows: 200,000 rows of 12 columns, release build of `sql-core`, the medians of three
runs of five each, on the same container as the entry below. It was busy with other work in the third run. Raw output in the
ignored `perf-results/`.

| | Lines | Medians |
| --- | ---: | ---: |
| Stacked bars; heatmap; bars by month | – | 36–46; 35–40; 43–82 ms |
| Pivot of 40 lines by 6 columns | 41 | 58, 59, 92 ms |
| Two levels | 2,041 | 82, 87, 88 ms |
| Three levels, four values | 44,041 | 266, 273, 272 ms |
| A line for every row, to the limit | 50,001 | 162, 167, 252 ms |

- **Kept: each value column read once, side by side**, not again for every group it is summed in (cell, subtotal, totals). The first
  version took about twice a chart's time for the smallest pivot; it now takes about one and a half times.
- **Accepted: the largest ones take a quarter of a second** on the UI thread, once for each change of a setting. They are at
  the limits of 200,000 rows and 50,000 lines. A worker would need its own copy of the rows or a lock on them, as for charts.
- **Painting** draws the lines and columns in view alone: 0.9 ms a frame at 50,000 rows, as the other kinds take; a dashboard of
  20 pivots follows the pointer in 1.3 ms with 8 in view and 2.3 ms with all.
- **Not measured:** a real graphics card, the terminal's painting on its own, native macOS and Windows.

## Lenz SQL: charts that group rows — 2026-12-28

Computing a chart's points, before and after rows are grouped, in release builds of `sql-core`'s ignored `plot_bench`: three
runs of each build in alternation, 15 plots a case, the median of the three medians. One Linux container (Xeon with AVX-512,
4 cores). Both builds draw the same points, checked by a digest of all 15 cases. Raw output in the ignored `perf-results/`.

| Rows that share no place | 1,000 rows | 50,000 rows | 200,000 rows |
| --- | ---: | ---: | ---: |
| Line over dates | 0.33 → 0.12 ms | 12.0 → 7.0 ms | 48.9 → 36.9 ms |
| Line over numbers | 0.13 → 0.01 ms | 5.9 → 1.6 ms | 24.3 → 12.6 ms |
| Scatter | 0.13 → 0.01 ms | 5.9 → 1.5 ms | 24.0 → 6.2 ms |
| Bars over distinct labels | 0.37 → 0.12 ms | 15.7 → 5.3 ms | 90.2 → 50.6 ms |
| Histogram | 0.23 → 0.07 ms | 9.0 → 4.0 ms | 37.0 → 20.8 ms |

- **Much of the gain belongs to this processor.** The old loop compared each row's series name with the known ones, two empty
  strings without a series column. Comparing two `String`s that never allocated takes 94 ns here, against 2 ns for
  allocated or longer ones. Series are now numbered, so no names are compared. Another processor may gain little.
- **Grouping 200,000 rows** (`group_bench`, one run of 9, medians): by day 68 ms, 12 categories 52 ms, 50,000 categories
  19 ms, their greatest ten 72 ms, 12 categories by 50,000 series 103 ms. It happens once for each change of the chart, on the UI
  thread as before, where bars over distinct labels took 90 ms. Kept there: a worker would need its own copy of the rows or a lock
  on them.
- **Not measured:** painting, the whole window's start and memory, a GPU, native macOS.

## The local gate: faster tests — 2026-12-29

The gate's tests on `main` before and after, in a Linux container with 4 cores and 16 GB: debug builds, two test programs at
a time. No test was removed.

| Step | Before | After |
| --- | ---: | ---: |
| All tests, already built | 214 s (one run) | 141–144 s (three runs) |
| Processor time of that run | about 780 s | about 465 s |
| Build from nothing | 335 s | 382 s |

The processor was the limit, so the figures below are processor seconds of the slowest programs.

| Test program | Before | After |
| --- | ---: | ---: |
| Lenz Code's window | 174 | 82 |
| Lenz Code's terminal | 143 | 84 |
| Lenz Code's core | 132 | 92 |
| Lenz SQL's window | 82 | 32 |
| Lenz Diff's window | 69 | 48 |
| Lenz Diff's terminal | 59 | 41 |

- **`opt-level = 1` for 29 dependencies in the dev profile.** They lay out, shape text, parse and draw: what the tests wait for. A
  build from nothing takes 47 s more, once; every debug build of the apps is faster to use too.
- **Discarded: the same for every dependency.** The run took 157 s in place of 214, but a build from nothing 673 s.
- **Discarded: the same for `lenz-content` and `lenz-engine`.** The canvas tests, which wrap much text, gained 9 processor seconds;
  the two crates then compile for 64 s of the build after each change to them.
- **Fixed: Lenz Code's window worked out an open command menu about five times for each frame.** Each time was some 300 rows with their
  disabled reasons. The layout now asks once. This is code of the app; not measured in a release build.
- **A walk down a menu draws one frame.** `simulate_keystrokes("down")` in a loop drew the window after each of up to 300 presses.
  `press_times("down", n)` sends the same key events and draws at the end (59 places).
- **Tests sleep while they wait.** 109 loops called `yield_now` until a worker was done, and took the processor from that worker.
- **Fixed: the map canvas counted crossings it did not need.** The search for an order of the parts goes on to the end of a column only
  while the count is below the best so far. The maps are the same.
- **Fixed: a folder's tests ran in the order the disk listed them.** Three Go tests failed on this container's disk and passed in
  its memory. A folder's own files now come first, then its folders, by name.
- **Four tests that failed at random were mended.** One clicked where the window's left stripe had moved a button from (15 of 96
  runs under load, then 0 of 200). One ran a query before its file had loaded. One took the status of the query before for its own
  (then 0 of 160). One gave 5 s to a line of 800,000 characters that needs up to 6 s beside other tests.
- **Temporary files are removed.** A save that ends after its test makes the test's folder again: 16,713 were left in `/tmp`
  after two days. `run-tests.py` gives the programs one folder and removes it.
- **Discarded again: three test programs at a time.** 129 s in place of 138, and two of the tests above failed.
- **No effect: temporary folders in memory** (74.8 against 75.1 s for four programs).
- **Left:** a DuckDB test that stops queries takes 23 s, most of it waiting beside others; the palette shortcut tests take about 10 s each.
- **Failures left:** the three runs after had the same 10 failures, all in Lenz Code's core and all from this container (it runs as root and
  sets variables of its own). `main` had 13 here, with the three Go tests, and random ones.
- **Not measured:** native macOS and Windows, and a machine with more cores.

## The local gate: one test build, two programs at a time — 2026-12-29

`scripts/ci-local.sh` before and after, one run each, in a Linux container with 4 cores and 16 GB. Debug builds, except the
last row.

| Step | Before | After |
| --- | ---: | ---: |
| Clippy, two passes, nothing built | 189 s | 158 s |
| Panic-prone sites | about 140 s (four runs) | 30 s (one run) |
| Tests: builds and runs | 1,207 s, dependencies partly built | 323 s to build from nothing, then 202 s |
| Lenz Code's window tests alone | 157–168 s | 51 s |
| Release builds, unchanged | 705 s | 735 s |

The clippy and panic-site figures before are somewhat high: the two ran at the same time once. Clippy's own work did not change.

- **One selection of features.** The gate's five steps for the adapters' tests each built the crates again for another `-p` or
  `--features` (52–92 s each), and ran tests that the workspace step had run. One selection covers them all. The names of the tests
  run before are all among those run now, but for one test split into five.
- **The fake language server is built with the tests.** Tests built it themselves with a nested `cargo build -p code-core`, which
  selects other features: about 110 s from nothing, with the tests that need it waiting. `LENZ_FAKE_LSP` now names the one that is built.
- **Fixed: Lenz Code sorted its commands at every key and frame of a menu.** `CommandId::grouped` sorted the whole catalog on each
  call, and `Keymap::hint` collected all of a command's chords to show the first. The list is now sorted once. In a debug build the
  window's tests fell from 157–168 to 95 s. Not measured in a release build.
- **Two tests did the same walk again and again.** The theme test stepped through the whole command menu for each theme (57 of
  those 95 s); it does so for the first, and opens the chooser directly for the rest. The terminal's palette shortcut test (45 s) is five
  tests, one for each place, that run at the same time.
- **Discarded: three test programs at a time.** About nine tests that wait with a deadline failed on 4 cores. With two, two of three
  runs had only failures of the code before (nine, most of them from running as root or from that container's variables). The third
  also had a test that read the settings before their background save was done. That test, and one like it, now wait for the save;
  each then passed 36 of 36 runs, twelve at once.
- **Fixed: tests that ran the same tests again too soon.** They waited for the results of a run, not for its tab to end, and until then
  the next run is refused. With 16 test threads on the 4 cores, 5 of 20 runs of four languages' tests failed on `main`; with the
  wait for the tab, 1 of 24 runs of nine files' tests did, in another test (`stop_during_the_build_leaves_nothing`), which is left as it is.
- **Random failures are older than the second program.** After those fixes, one of four full runs failed at random with one program
  at a time, and two of four with two. Five more tests were mended: each looked at a tab, a menu or a screen before it was
  ready, or named a program that does not exist. One was only slow: three find tests parsed 50,000 lines to reach a limit of
  10,000 matches, and use 20,000 lines now (2.5 s in place of about 15). One program at a time takes about 265 s, two about 175 s.
- **Discarded: `opt-level = 1` for the workspace's crates in the dev profile.** `code-core` alone had compiled for more than 165 s
  when it was stopped, against 53 s for all the test programs after a change to it without the option.
- **Left out: `lenz-tui`'s own `gui-test` feature.** No gate has run its tests, and two of them fail
  (`markdown_tui_offline_pr_real_prompt_and_source_hunks` and `pr_click_shows_a_persistent_loader_…`).
- **Release builds only before a release.** They were the longest part left, about 12 minutes from nothing, so the gate now makes them
  and checks the size limit only with `--release`.
- **Not measured:** native macOS and Windows, a machine with more cores (`run-tests.py --programs N`), a gate with nothing
  to build.

## Language Tools — 2026-12-29

The page that lists and installs language servers and debuggers must cost nothing until it opens. The branch against `main`,
five rounds each in alternation; medians, and in brackets the lowest and highest median of a round. One Linux machine,
software rendering, under a heavy load of other programs (load 40–100), so only the two figures of one row compare. Raw
samples in the ignored `perf-results/`.

| Workload | `main` | With the page |
| --- | ---: | ---: |
| Lenz Code, warm launch to readable | 267 ms (225–392) | 264 ms (205–409) |
| the same, first launch | 270 ms (222–353) | 255 ms (213–335) |
| Ten tabs and an inventory, settled | 219.9 MiB (216.6–220.7) | 221.7 MiB (218.8–223.5) |
| the same, peak | 248.2 MiB (244.9–250.0) | 246.3 MiB (244.7–255.0) |
| Terminal editor, first text of 100,000 lines | 53.7 ms (34.8–78.5) | 53.0 ms (37.7–139.9) |
| Terminal editor, key to first output | 0.92 ms (0.8–1.1) | 1.01 ms (0.9–1.5) |
| Terminal editor, settled memory | 60.0 MiB (58.0–70.3) | 60.7 MiB (59.3–69.4) |

- **No reproducible change in time.** The terminal editor's first feedback read 13.6 ms and 23.9 in these rounds, with one
  sample a round. Sixty alternating starts of each build then gave 6.8 and 7.3 ms to the first output, and 17.2 ms to the first
  text for both.
- **Memory:** the 1.7 MiB of the ten tabs are under 1 % and within the rounds' spread; part of it may be the larger program.
  Opening and closing the page 20 times goes from 181.1 to 181.7 MiB in the desktop editor and from 24.9 to 25.1 in the terminal
  one, and stays there.
- **The programs grow** by 0.36 MB to 110.4 MB (desktop) and by 0.30 MB to 80.1 MB (terminal), stripped. `lenz` holds none of it.
- **Rows are looked for in the background,** when the page opens and after an install. What Debug misses is looked up on the
  interface's own thread: a few file checks, once per failed start.
- **Found by use: Go's caches.** An install of gopls left 576 MB in its folder, 43 MB after npm's and Go's caches are deleted. Go
  makes its module cache read-only, so the install asks for one that can be deleted (`GOFLAGS=-modcacherw`).
- **Measured before the fixes of the review,** which change what rows say and how a choice is written to `providers.json`, and
  nothing at launch. Not measured: a GPU, native macOS, Linux on ARM64, Windows.

## Test results as a tree — 2026-12-28

The Run and Debug windows list the last run's tests. The list must cost nothing until it shows, and keep up with a runner that
reports quickly. The branch against `main` before it, five rounds each in alternation; medians, and in brackets the lowest and
highest median of a round. One Linux machine, software rendering, loaded by other programs all the while (load 10–30), so
only the two figures of one row compare. Raw samples in the ignored `perf-results/`.

| Workload | `main` | With the list |
| --- | ---: | ---: |
| Lenz Code, warm launch to readable | 217 ms (208–299) | 194 ms (163–296) |
| the same, first launch | 222 ms (200–236) | 191 ms (162–252) |
| Ten tabs and an inventory, settled | 206.7 MiB (198.9–208.0) | 207.9 MiB (205.4–210.1) |
| A typed character shown, 2.9 MB file | 12.9 ms (9.8–15.0) | 13.9 ms (10.2–15.9) |
| Save, the same file | 7.5 ms (7.3–8.0) | 7.3 ms (7.2–9.8) |
| Terminal editor, first text of 100,000 lines | 29.3 ms (27.0–35.5) | 31.1 ms (25.0–40.0) |
| Terminal editor, key to first output | 0.75 ms (0.7–0.8) | 0.74 ms (0.6–0.8) |
| Terminal editor, settled memory | 59.8 MiB (57.1–63.0) | 63.0 MiB (49.3–67.0) |

- **No reproducible change.** Every difference is smaller than the spread of the rounds of one build. Neither the faster launch
  nor the 3 MiB of the terminal editor is a result.
- **10,000 results in 200 files** (`core_test_view`, medians and 95th percentiles): one more result costs 0.99 and 1.9 ms with
  some files open (1,613 rows), 6.5 and 7.8 ms with all open (10,400 rows), and 0.009 ms while the list is hidden. The target
  was 8 ms; the slowest single one with all open was 8.5. The first 10,000 results show 36 ms after they are reported.
- **Drawing goes by what is visible** (`test_panel_perf`, 10,000 open rows): 0.40 ms in the desktop editor and 0.31 in the
  terminal one, 0.51 and 0.47 at the 95th percentile.
- **Memory does not grow with runs:** 47.7 MiB after the first run of 10,000 results, 44.3 after ten more.
- **Kept simple:** all rows are made again for each batch of results. Changing only the rows of the file that reported would
  save most of the 6.5 ms, for a second way to build the list that must agree with the first.
- **Discarded: the first measurement of a run started again.** It showed 0.1 ms: the file had unsaved text, so the run was refused.
  The probe now saves and checks that tests run; a run started again takes 31–53 ms to show.
- **Measured before the last fixes** of the review, which change what a row opens and not how the list is made. Not measured: a
  GPU, native macOS, Windows.

## Running and debugging in eleven languages — 2026-12-27

Ruby's part was measured against 0.0.36 ([report](research/ruby-debugger-performance.md)). Each step after it was measured
against the build before it: launches of the two builds in strict alternation, 20 each, medians; ten tabs at rest; typing and
saving in a file of the step's language. One Linux machine, software rendering, at times loaded by other programs, so only the
two figures of one row compare. Raw samples in the ignored `perf-results/`.

| Step, new against before | Open this repository | Open about 40,000 files | Ten tabs at rest, the same two |
| --- | ---: | ---: | ---: |
| Several programs, Compound | 176.8 / 176.8 ms | 179.3 / 180.9 ms | 226 / 224, 224–229 / 231–232 MiB |
| Python | 172.8 / 166.6 ms (order swapped: 173.8 / 175.0) | 176.8 / 177.0 ms | 223.8 / 223.6, 217.3 / 218.0 MiB |
| Java | 162.6 / 171.7 ms | 168.6 / 168.7 ms | 225.2 / 224.4, 269.1 / 268.0 MiB |
| JavaScript, TypeScript, Bun | 166.8 / 172.7 ms | 181.1 / 179.0 ms | 223.9 / 225.8, 257.6 / 256.4 MiB |
| Rust | 188.6 / 187.8 ms | 193.2 / 190.2 ms | 225.4 / 223.6, 240.7 / 242.8 MiB |
| Choosing a version | 174.7 / 172.7 ms | 168.6 / 170.7 ms | 225.6 / 225.6, 241.4 / 241.2 MiB |
| Choosing a test runner | 218.1 / 222.1 ms | 179.7 / 183.4 ms | 226.4 / 227.9, 239.3 / 236.1 MiB |
| C, C++, Kotlin, Blood, Rattle, shell | 162.6 / 172.7 ms | not measured | 227.3 / 225.3 MiB |

- **Preserved:** a typed character shows in 5.3–5.4 ms and a save takes 10.4–10.5 ms before and after each step from Python on.
- **Go's folder costs 5–10 MiB.** With `_test.go` tabs from 40,000 files, ten tabs rest at 209.4 MiB against 199.2. About 1 MiB
  is data; the rest is freed memory that the allocator keeps, and it does not grow with 40 tabs. Kept as it is.
- **Results are read quickly.** 10,000 results: Maven's in 29 ms, Gradle's in 41, JavaScript's runners' in 9–14. Lenz's own
  reporters cost the test run itself 0.02–0.6 s for 10,000 tests (Jest most: it looks up each test's line).
- **Size.** The last step grows the stripped desktop editor from 106,789,616 to 110,018,608 bytes and the terminal one from
  75,746,832 to 79,835,984, mostly for the parsers of Blood and of Rattle's contract files. `lenz` is now 88,582,344 bytes of the
  gate's 90,000,000.
- **Fixed: a Kotlin file was parsed once for each failed test.** Rerun Failed Tests with 600 tests of one file took 34.7 s in a
  debug build, and takes 0.5 s with one parse for each file.
- **Fixed: the Bats formatter was quadratic** where a failed test printed a colour code: it replaced control characters one
  character at a time in Bash. Two long outputs took 301 s in its test, and take 1.2 s with one replacement for each code and each
  line cut at 64 KB first.
- **Discarded: launches in blocks.** Ten launches of one build and then ten of the other showed a slower start in the 40,000-file
  folder (332–374 against 180–251 ms) that alternating launches do not.
- **Not measured:** the whole feature against 0.0.36 beyond Ruby's part, the terminal editor after Ruby's part, a GPU, native macOS.

## GPUI 0.3 and the dependency refresh — 2026-12-22

GPUI has its own repository and crates.io releases now: `gpui` and `gpui_platform` 0.3.0 replace the Zed v1.29.2 tag. Its
README's calloop and khronos-egl patches stay; the async-task patch is no longer listed there and is gone. The vendored
Linux crate is the released `gpui_platform_linux` 0.3.0 with the X11 Escape fix, which upstream still lacks. Beside it: SQLite 3.55,
notify 9, resvg 0.51, lzma-rust2 0.27, windows-sys 0.101 and the C# grammar 0.25. Against 0.0.34 on one Linux machine;
medians.

| Workload | 0.0.34 | Now |
| --- | ---: | ---: |
| Lenz Code, launch to readable, **real GPU** (headless Wayland compositor, 12 launches) | 152.2 ms | 150.1 ms |
| the same, memory after it | 101.1 MiB | 101.9 MiB |
| Lenz Code, warm launch to readable, software rendering (2 × 6 launches) | 148.3, 152.6 ms | 162.7, 171.8 ms |
| Lenz Code, ten tabs and an inventory, settled, software rendering | 215.6, 215.1 MiB | 222.2, 223.8 MiB |
| Lenz Diff, launch to first paint, small / 100k lines, software rendering (12 launches) | 102 / 181 ms | 106.5 / 186 ms |
| Lenz Diff, memory after it, same cases | 204.8 / 250.3 MiB | 171.9 / 223.2 MiB |
| Lenz Diff in a terminal, first paint / settled memory, 100k lines | 19.2 ms / 49.8 MiB | 19.1 ms / 50.3 MiB |

- **Lenz Code's slower launch belongs to the software renderer.** Marks in both builds place it after the window is made: the
  wait for the first frame with text grew from 33 to 45 ms, and a profile puts 20–30% more work in each of Mesa's software
  rendering threads. On a real GPU the same marks differ by at most 3 ms and the launch does not. To measure there without
  the user's desktop, run `sway` with `WLR_BACKENDS=headless` in its own `XDG_RUNTIME_DIR`.
- **Size.** The stripped release `lenz` grows from 83,043,824 to 85,845,736 bytes: 1.46 MB with the libraries, 1.34 MB with
  GPUI. The C# grammar, left out at 0.24 for its 2 MB, adds 68 KB at 0.25. GPUI brings a second zbus (6, beside
  accesskit's 5), so holding notify-rust back no longer avoids it.
- **Not taken:** resvg 0.49 for one copy shared with GPUI. It lacks 0.50's nesting limit and 0.51's fixes for panics, and Lenz draws SVG
  files it did not write.
- **Not covered:** native macOS, Windows, Lenz SQL's launch, X11 on a real GPU.

## The desktop apps' new frame and interface font — 2026-12-22

The three desktop apps draw their bars, lists and dialogs in an embedded sans font and code in the user's monospace
font. Release builds against 0.0.33 on one Linux machine, private X display, software rendering; medians.

| Workload | 0.0.33 | Now |
| --- | ---: | ---: |
| Lenz Diff, launch to first paint | 107 ms | 100 ms |
| Lenz Diff, memory after it | 212.2 MiB | 212.5 MiB |
| Lenz Code, warm launch to readable (24 launches) | 184.5 ms | 155.8 ms |
| Lenz Code, fresh launch to readable (24 launches) | 181.9 ms | 154.5 ms |
| Lenz Code, ten tabs and an inventory, settled | 239.0 MiB | 217.0 MiB |
| the same, peak | 278.9 MiB | 249.8 MiB |
| Lenz SQL, launch to code on screen (8 launches) | 241.7 ms | 145.3 ms |
| Lenz SQL, memory after it | 242.6 MiB | 244.0 MiB |
| Lenz SQL, CPU for a run and 150 rows of cursor movement | 17.1 s | 15.3 s |

- **Finding the fonts is the launch's cost on Linux.** The first text drawn in a family makes the text system look the family
  up, and each fallback family again. `lenz_gpui::ui::prewarm` asks for the two fonts before the window opens, and interface
  labels use only letters the embedded font has (other signs come from the icon font), so no fallback is looked up.
- **Undo, redo and save in Lenz Code** moved between frames from run to run in both builds (undo 2.2–10.6 ms, save
  4.9–13.6 ms over three runs each), so the runs show no difference. Edits took 14.0–15.9 ms in both.
- **After the interface font became Inter**, with icons in the menus and a status bar of fixed widths, Lenz Code was measured
  once more against 0.0.33 (12 launches each, medians): warm launch 186.8 ms before and 139.8 ms now, fresh launch 191.7 and
  140.0 ms, ten tabs and an inventory 246.3 and 217.7 MiB settled, 277.3 and 249.0 MiB at the peak. Editing latency was not
  measured again.
- Not measured: GPU rendering and macOS.

## The terminal apps' new frame — 2026-12-22

The three terminal apps got one top bar, headings without boxes, one status bar and one look for dialogs. Release builds against the commit
before the change, on one Linux machine in an owned PTY, times to the PTY's bytes; medians.

| Workload | Before | Now |
| --- | ---: | ---: |
| Lenz Diff, a repository, launch to first comparison text (4 launches) | 8.5 ms | 9.2 ms |
| the same, memory | 12.8 MiB | 13.0 MiB |
| Lenz Diff, two texts of 100,000 lines all different, peak | 398.7 MiB | 397.3 MiB |
| Lenz Code, launch to first text (3 and 5 launches) | 13.1 ms | 14.2 ms |
| Lenz Code, key to first byte | 0.61 ms | 0.65 ms |
| Lenz Code, peak | 65.3 MiB | 62.3 MiB |
| Lenz SQL, launch to first text (5 launches) | 6.2 ms | 6.8 ms |
| Lenz SQL, key to first byte, editor and grid | 0.76, 0.72 ms | 0.92, 0.78 ms |
| Lenz SQL, memory after a run | 42.9 MiB | 43.7 MiB |

- The differences are at most about a millisecond and a mebibyte, and the ranges of the runs overlap for every time.
- **Memory a few seconds after the 100,000-line comparison** was about 52 MiB in two of the old build's four runs and about 400 MiB in the
  other two, and 51–55 MiB in the new build's four. Four runs are too few to call that an improvement; the peaks agree.
- Not measured: a long stress of Lenz SQL's new frame, a terminal's own painting, macOS and Windows.

## Now and After, the map and the way between them — 2026-12-20

Lenz Code at `08abf8b8` against `b5792d12`, the commit before a canvas had states, maps and a key to its signs. Release test builds on one
Linux machine, no display, two runs each; medians of 300 draws at 1440 × 900 (`canvas_perf`):

| A desktop frame | Before | Now |
| --- | ---: | ---: |
| without a canvas | 0.045–0.050 ms | 0.046–0.047 ms |
| 15 stops | 0.070–0.073 ms | 0.075–0.076 ms |
| 120 stops, 240 ways | 0.073 ms | 0.080 ms |
| the same while it scrolls | 0.145 ms | 0.164 ms |
| the same, every stop open | 0.075–0.076 ms | 0.083 ms |
| the same, a step in each draw | 0.657 ms | 0.672–0.694 ms |
| a map of 40 stops, 80 ways | | 0.32 ms |
| the same while it scrolls both ways | | 0.62–0.65 ms |
| the same on its way to its other state | | 0.46 ms |

- **The key under the canvas** is what a canvas of steps costs more: its signs and words are painted in each frame.
- **The way from one state to the other** lasts 180 ms, at most 11 frames at 60 Hz, and asks for none after its end. GPUI keeps the
  opacity of an element to itself, so what goes and what comes is covered by the ground's colour instead.
- **Placing a map's stops and lines** (`canvas_layout_perf`): 24 ms for 20 stops with 40 ways, 40 ms for 40 with 80, 29 ms for 40 with
  240. It is done once for each state of a drawing, on the worker that checks it. A canvas of steps takes as long as before: 2.4 ms for 15
  stops with 18 ways, 0.5 ms for 120 with 240.
- **The Walkthrough and the terminal** (`gui_walk_frames_perf`, `tui_walk_frames_perf`): twelve steps open cost a desktop frame 0.40 ms in both, a
  terminal frame 0.24 ms before and 0.24–0.25 ms now. While scrolling, a desktop frame took 0.47–0.48 ms before and 0.47–0.53 ms in seven runs
  now; they fall into two groups, and the lower one is where it was.
- **Stress** (`canvases_stress`, 60 s each): memory once nothing is open settles at 43.4–44.6 MiB before and 45.5–47.0 MiB now, and does not
  rise over the minute. The longer run was not repeated.

Not measured: program sizes, start, GPU memory and frames on a physical display, macOS and Windows.

## Long values at the end of a line — 2026-12-20

Lenz Code at `5bcd8c1c`. A value an agent gives a line stands at the line's end, cut to the room there. The window shaped all
of it in every frame and looked for the cut from its end, so the time grew with the square of its length. Release test build,
one Linux machine, one run each, a list of one-digit numbers; a frame with the value opened in full:

| Value | Lines opened | Before | Now |
| --- | ---: | ---: | ---: |
| 4 KiB | 2,049 | 2.2 ms | 0.4 ms |
| 64 KiB | 32,769 | 454 ms | 0.5 ms |

- **Kept: the core gives both apps at most 1,000 letters** for the end of a line. The popup was not the cause: it draws only the
  lines in view. Looking for the cut from the front was not tried, since the order on the screen is another one in
  right-to-left text.
- **A value over 64 KiB is not laid out** with a line for each entry. One of 64 KiB takes about 90 ms from the press to its popup.
- **What is left.** A long message of a problem is still cut in the old way. An open stop on a canvas with a value of 64 KiB costs about 7 ms
  a frame, one of 900 KiB 13 ms, and that one takes 1.3 s to open in full; then a frame is under 3 ms.
- **Usual values** (`gui_walk_frames_perf`, `tui_walk_frames_perf`, two runs each, twelve steps open), `df998cad` and this commit: a desktop
  frame 0.40 and 0.40–0.44 ms, while scrolling 0.46–0.49 and 0.49–0.55 ms; a terminal frame 0.24–0.25 ms in both. The slower of the two new
  runs was as much slower without steps (0.46 against 0.41 ms while scrolling), so the machine explains it, not the change.
- **Stress** (`canvases_stress`, 300 s): 1,105 cycles; memory once nothing is open rises from 43.2 to 43.9 MiB in the first half and
  stays at 43.8–44.0 MiB in the second. One minute, the usual length here, only shows the rise.

Not measured: program sizes, start, GPU memory and frames on a physical display, macOS and Windows.

## What the AI features cost — 2026-12-20

Lenz Code at `3aa5e43e`, with only the connection to Claude Code, the Walkthrough and canvases left, against `main` at `49b41436`,
which has no AI. Release builds of both on one Linux machine, in turns, on private displays with disposable settings folders.

| | `main` | Branch |
| --- | ---: | ---: |
| `lenz-code`, stripped | 98.0 MB | 99.3 MB |
| `lenz-code-tui`, stripped | 69.7 MB | 70.8 MB |
| Start until a file can be read, AI Features off; on, median of 40 | 182.9; 182.7 ms | 181.9; 184.6 ms |
| Ten tabs, settled memory, off; on (one run) | 235.5; 235.7 MiB | 235.7; 236.0 MiB |
| Wake-ups in 20 idle seconds, off; on | 1,386; 1,383 | 1,383; 1,384 |
| Editor workload: edit, Save, two runs | 15.9; 13.3 ms | 15.3–15.9; 13.3–13.4 ms |
| Terminal app: first content, two runs | 18.9, 19.9 ms | 19.3, 19.6 ms |
| Terminal app: input to first output, two runs | 0.69, 0.70 ms | 0.76, 0.72 ms |

- **The removal took 8.5 MB out of `lenz-code` and 11.3 MB out of `lenz-code-tui`**, against `3c71adb7`. The
  desktop app is built from 686 crates where it was 724, the terminal app from 300 where it was 394. What is left adds no outside
  package to the lock file. Which part of the size came from packages and which from Lenz's own code was not measured.
- **Started in pairs**, the branch minus `main` is −1.6 ± 0.7 ms with AI Features off and +1.1 ± 1.0 ms with them on: no cost that
  these 40 starts can show.
- **Frames**, two runs: in the window, 1440 × 900 (`canvas_perf`), 0.044 ms without a canvas, 0.066–0.067 ms with 15 stops, 0.070–0.071 ms
  with the most there can be and 0.133–0.134 ms while that one scrolls. The files around it are small, so these do not compare
  with the entry on canvases. Frames and keys with twelve steps open repeat the next entry: 0.40 ms against 0.19–0.20 ms for a
  desktop frame, 0.24 against 0.20 ms for a terminal frame, and a key in 10,000 lines 0.42–0.54 against 0.03–0.19 ms.
- **Stress** (`canvases_stress`, schema 2, 60 s): 239 cycles, 7,648 drawings over the connection in both apps. Memory once nothing is
  open is 43.2–43.7 MiB from the first seconds to the end.

Not measured: GPU memory and frames on a physical display, a long session, macOS and Windows.

## Claude Code in the terminal, and the Walkthrough — 2026-12-20

Lenz Code at `3d6ed6d0` against `2412b9e5`, the last commit without the connection. Release builds of both on one Linux
machine, in turns, on private displays with disposable settings folders. With AI Features on, a window listens on a local port
and writes Claude Code's plugin folder and lock file, off the UI thread.

| | Before | Now |
| --- | ---: | ---: |
| Start until a file can be read, AI Features off, median of 80 | 184.0 ms | 183.9 ms |
| The same, AI Features on, median of 80 | 184.4 ms | 183.3 ms |
| Ten tabs, settled memory, AI Features off; on (one run) | 248.5; 251.1 MiB | 248.8; 251.9 MiB |
| One idle minute, wake-ups of the whole process, off; on | 4,034; 4,036 | 4,034; 4,032 |
| Terminal app, first content, two runs | 18.1, 18.7 ms | 18.4, 19.7 ms |
| Terminal app, input to first output, median, two runs | 0.77, 0.78 ms | 0.66, 0.86 ms |
| Editor workload, edit and save median, two runs | 15.9 and 13.3–13.4 ms | 15.9 and 13.3 ms |

- **The listener does not wake.** Its one thread had no wake-up in the minute. The others are the display's and the clock's, as before.
- **A first series misled.** With 24 starts a side in a fixed order, the new build looked 2–4 ms slower. With the order rotated,
  80 starts and a copy of the old build as a third side, the difference in pairs is −0.01 ± 0.67 ms, and −0.20 ± 0.58 ms for
  the old build against itself. With AI Features on it is −0.82 ± 0.67 ms.
- **Twelve steps open** (`gui_walk_frames_perf`, `tui_walk_frames_perf`, three runs; `walk_typing_perf`, one run), median without and with them:
  a desktop frame at 1440 × 1200 0.19 and 0.39 ms, while scrolling 0.41 and 0.47–0.50 ms (p95 0.42 and 0.77–0.79 ms); a terminal
  frame at 160 × 56 0.20 and 0.24 ms, while scrolling 0.24–0.25 and 0.26 ms; a key typed in 10,000 lines 0.05–0.17 and
  0.48–0.56 ms. The key pays for finding the steps' lines again. Kept: all of it is far under a frame, and only while a Walkthrough is open.
- The desktop program's code and read-only data grow by 0.27 MB.

Not measured: GPU memory and frames on a physical display, memory over a long session with Claude Code, macOS. Claude Code's
own memory is its own, as in any terminal.

## Canvases — 2026-12-19

The layout and the chart of a canvas, measured on an earlier build of this work, in which a chat drew them; they are the same now that Claude Code
does. Release
probes in the test binaries, no display, three runs each, medians:

- **Frames.** In the window, 1440 × 900, 0.077–0.078 ms without one, 0.117 ms with 15 stops, 0.119 ms with the most there can
  be (120 stops, 240 ways) and 0.233 ms while that one scrolls. In the terminal app, 160 × 48, 0.223, 0.278 and 0.317–0.319 ms.
- **Layout** (`canvas_layout_perf`), the slowest of each kind: 2.5–2.7 ms for 15 stops with 18 ways, 1.9–2.0 ms for 12
  with 15, 0.54 ms for 120 with 240; placing the text, at most 0.14 ms. It is done once for each drawing in the worker that
  checks it, and the text again when a stop opens or the width changes. A frame that changes nothing takes 1.6 µs for both.
  The smaller graphs are the slower ones: there every placing of the lines is tried. Leaving out placings that cannot become
  the best one any more brought the search from 552 to 96 ms in the prototype, with the same result.
- **An edit beside a canvas.** A keystroke in a 20,000-line file that 60 stops go through took 124 ms once lines had moved, as
  first written: every stop looked for its lines in the whole file. Splitting and hashing each file once brought it to 1.8 ms,
  and 0.23 ms while no line has moved.
- **Stress** (`canvases_stress`, both apps in one process): 600 s, 6,894 cycles of 16 canvases drawn, drawn again, walked,
  hidden, resized and closed. Memory once nothing is open: 37.4 MiB at the start, then 54.9–56.5 MiB from the first minute to
  the last. A first run rose from 55 to 89 MiB, 5.6 KiB a cycle. Nearly all of it was the test's own: a record of every
  question, and timers waiting for the test's clock. Tracing the allocations named both. The app's share was a list of the
  canvases used last, which kept closed ones; it now keeps only the open ones.

## Removed: AI Chat, Agents, Trace, Sketch and Recording — 2026-12-18 to 2026-12-20

Built on a branch, measured, and taken out before they reached `main`: Claude Code in Lenz's terminal does the asking. What the
measurements said, for anyone who tries again; the full entries and the code are in the commits of pull request 98, up to `e8c4ea09`.

- **One running Claude Code is cheaper than one for each question.** Three related questions, Claude Haiku 5.5, five runs a side:
  41 s [34–54] against 59 s [53–61], and 29% less at Claude Opus 5.5's prices. The second question cost a third, since the code was
  not read again. A resting process holds about 156 MiB.
- **Count tokens added, not re-read ones.** A first question was reported as 258,042 tokens, most of it one conversation's own
  text read again from the cache at each turn.
- **Send references, not code.** A pack of context for an agent that reads the project itself was the rest of that question. The
  pack took 217–223 ms for 10,000 files, 205–226 ms of it the repository map. Four maps that keep less text saved 8–11 MiB and
  were 5–55% slower; none was kept.
- **An interrupt sent right behind a question** is acknowledged and ignored; repeated every 500 ms it works.
- **A light that moves while an agent works** repaints the window every 80 ms. Without a graphics driver that took 72–76% of a
  core, 3% of it in Lenz's own thread.
- **A probe's own pace can look like a leak.** Moving between two files thousands of times a second rose from 35 to 62–66 MiB; with
  5 ms between cycles there was no rise.
- **Size.** With all of it the stripped `lenz-code` grew from 98.0 to 107.8 MB and `lenz-code-tui` from 69.7 to 82.2 MB. What
  stays adds [1.3 and 1.2 MB](#what-the-ai-features-cost--2026-12-20).

## Lenz SQL release validation — 2026-12-07

The first full measurement of Lenz SQL (SQLite, DuckDB through the CLI, PostgreSQL, Redshift untested), and Lenz Code
and Lenz Diff against `main` (`a09ceac`), which has no Lenz SQL. Candidate: the Lenz SQL branch with every ticket in
(code as `2e9ea05`). Normal release profiles, each terminal app built alone; private Xvfb with lavapipe, owned PTYs
of 120 × 36. Lenz SQL has no earlier baseline, so its figures are absolute, three rounds each.

Lenz Code and Lenz Diff, three runs in alternating order (baseline, candidate; candidate, baseline; baseline,
candidate) of the ticket 12 collectors and the terminal Diff's `tui-bench.py`:

- Code GUI warm launch median of 20: baseline 158.5–160.7 ms, candidate 158.0–160.5 ms; fresh-cache 156.5–160.6
  against 158.6–160.5 ms. Ten tabs settled RSS 216.9–220.2 against 218.6–219.1 MiB.
- Code GUI edit 15.9 ms, Undo 2.2 ms (one baseline run 3.3 ms) and Save 13.3 ms in both.
- Code TUI first content 11.9–12.5 against 10.8–12.9 ms; input first byte median 0.70–0.96 against 0.76–1.03 ms;
  stress median 0.83–0.86 against 0.78–0.84 ms; idle CPU 0 in both. Settled RSS first read 45.4, 53.1, 45.4
  against 53.4 MiB in all three; three more pairs read 53.4–53.5 against 53.2–53.7 MiB (peak 61.6–62.7 against
  61.3–62.7 MiB). So `main` read the lower level in 2 of 6 runs and the candidate in none; the typical level is
  the same (53.1–53.5 against 53.2–53.7 MiB). The lower level is not the baseline's alone: ticket 16's branch
  candidate read 45.8 MiB in one of its three runs. What selects it was not found.
- Diff TUI first paint 3.2–4.5 against 3.2–4.5 ms, first content 19.8–22.5 against 20.7–23.1 ms, input first byte
  median 0.50–0.60 against 0.55–0.86 ms, idle output and CPU 0, settled RSS 50.2–51.0 against 50.4–50.5 MiB.
- Diff GUI (`startup-bench.py`, a two-file comparison, ten alternating launches each after a warm-up): first paint
  118–129 against 118–125 ms (medians 121.5 and 119.5); RSS 3 s after paint 207.6–208.5 against 208.9–210.4 MiB
  (medians 208.1 and 209.5), higher in every candidate launch. Eight more alternating pairs read from
  `smaps_rollup` put all of it in file-backed pages: anonymous memory 63.4–64.0 against 63.2–64.3 MiB, the
  executable's own resident pages 27.4–28.1 against 29.1–29.5 MiB (stripped executables, six pairs). The sections
  barely changed (`.text` +3.7 KB, `.rodata` equal); consistent with the touched code spreading over more pages
  after the shared crates changed (not measured). Such pages are page cache shared between processes.
- Stripped executables against `main`: `lenz-code` +459 KB, `lenz-code-tui` +557 KB (the host profile, the shared
  tree and the run gutter's host controls), `lenz-diff` +3.8 KB, `lenz-diff-tui` +0.9 KB.

Lenz SQL (ad-hoc probes beside the raw samples; a 200,000-row table `big(id, label, value)`; PostgreSQL 18 in a
disposable local container without TLS):

| Workload | SQLite | DuckDB (CLI) | PostgreSQL |
|---|---|---|---|
| Terminal first content (PTY) | 4.6–5.5 ms | 5.1–5.4 ms | 5.3–5.4 ms |
| Terminal F9 to first page shown | 2.1–2.5 ms | 7.9–8.8 ms | 12.2–17.1 ms |
| GUI Ctrl+Enter to first damage | 28.6–29.7 ms | 9.5–11.8 ms | 9.5–11.7 ms |
| Terminal RSS with 200,000 rows fetched | 89.0–89.6 MiB | 83.5–84.4 MiB | 87.2–87.6 MiB |
| GUI RSS after 400 Fetch More | 271.8–272.5 MiB | 266.6–267.1 MiB | 270.1 MiB |
| Run/Stop cycles in 60 s (terminal) | 238–239 | 232 | 237 |
| Ctrl+F2 to "Stopped" shown, p50 / max | 0.9 / 1.6 ms | 8.7 / 10.8 ms | 2.4 / 6.0 ms |
| RSS over the cycles, start → end | 44.4–44.8 → 44.9–45.2 MiB | 40.1–40.5 → 40.3–40.7 MiB | 43.8–44.2 → 44.0–44.4 MiB |
| Idle, CPU ticks per 10 s (GUI / terminal) | 2–3 / 0 | 2–3 / 0 | 2 / 0 |
| Idle RSS (GUI / terminal) | 246 / 43–44 MiB | 242–243 / 40 MiB | 245 / 43–44 MiB |

- GUI startup: window mapped 29–33 ms, first damage 82–91 ms, settled (last damage before 0.5 s quiet) 600–610 ms
  in every kind. After Ctrl+Enter the GUI's last damage before quiet is 122–125 ms in every kind: the run timer's
  repaint, not result arrival, so only first damage is reported above.
- Fetching the 200,000 rows page by page took 0.20–0.23 s in the terminal (400 Fetch More, each until its count
  shows). The GUI loop waits for 0.12 s without damage after each key and does not read the count; one more SQLite
  run's screenshot showed "200000 (truncated at the result bound) rows". Holding the rows adds about 45 MiB over
  idle in the terminal and about 26 MiB in the GUI; why they differ was not investigated.
- The cycles ran 60.0–60.3 s each (actual), three rounds per kind: 2,122 stops in all, every one shown. Each DuckDB
  Stop restarts its CLI process (about 52 MiB of its own, not counted above).
- Stripped `lenz-sql` 107.8 MB and `lenz-sql-tui` 80.1 MB: 9.8 MB (+10.0%) and 10.5 MB (+15.1%) above this
  `lenz-code` and `lenz-code-tui`, from the TLS, async runtime, PostgreSQL client and keyring code (ticket 04
  accepted +4.8 and +7.0 MB for that) and Lenz SQL's own core.

No optimization was tried in this round, so nothing succeeded or failed. Not measured: Lenz SQL first paint (no
marker exists; GUI startup and Ctrl+Enter end at XDamage), the GUI's row count (except in that one screenshot), GUI
Run/Stop cycles and Stop latency (terminal only), the Diff GUI beyond startup, and the cost of the dialect-aware
statement splitter on its own (not isolated; Lenz SQL was measured on the candidate only). Inconclusive: Lenz Code's
terminal settled RSS levels (above); the Diff GUI's executable page layout was measured, not changed.

XDamage and PTY feedback are not physical display latency; RSS samples are not GPU memory or leak proof. Lenz SQL
idle uses a connected console with the panel shown (the earlier tickets' probe). Native macOS and Windows remain
unmeasured; Redshift was not measured. Raw samples, probes, run scripts, `config.txt` (source commits) and each
build's `SHA256SUMS` are in ignored `perf-results/lenz-sql-10/`.

## Shared tree component — 2026-12-07

Lenz Code's explorer moved onto a tree component shared with Lenz SQL: row model, key actions, scrolling and speed
search in `lenz-content`, painting and key mapping in the GPUI and terminal toolkit crates. Baseline `be5376c` against
the candidate `5d80ed4`, normal release profiles (the terminal app built alone), six rounds in ABBA order (baseline,
candidate, candidate, baseline, baseline, candidate) of the ticket 12 collectors plus two ad-hoc explorer probes: a
folder of 20 subfolders × 50 files and 2,000 root files; with the explorer focused, Home, expand, collapse, Down, End
and a one-letter speed search (the terminal also Page Up/Down), 30 measured rounds after 3 warm-up rounds.

- GUI warm launch median of 20: baseline 158.3–158.8 ms, candidate 156.3–158.6 ms; fresh-cache 157.6–160.5 against
  156.4–158.4 ms. Ten tabs settled RSS 218.0–220.7 against 217.9–219.3 MiB.
- GUI explorer keys: every key's first damage 15.0–16.0 ms in both builds. That is the frame cadence, so this probe
  only shows that no key misses a frame; it cannot show sub-frame work.
- GUI edit 15.9 ms and Save 13.3 ms in both. Undo medians first read 2.2 ms against 2.7–5.4 ms; three more pairs read
  2.2–6.5 against 2.2–2.8 ms. Undo samples spread from 1 to 16 ms in both builds, so this shows no difference.
- TUI first content 10.5–11.7 against 10.8–12.9 ms; input first byte median 0.75–1.17 against 0.73–0.95 ms; stress
  median 0.83–0.85 against 0.80–0.97 ms; idle CPU 0 in both; settled RSS 53.5–55.9 against 45.8–53.8 MiB.
- TUI explorer first PTY bytes (per-run medians): Down 0.57–0.60 against 0.60–0.64 ms, Page Down 0.65–0.80 against
  0.69–0.89 ms, expand 1.10–1.17 against 1.12–1.26 ms, speed search 0.72–0.88 against 0.71–0.89 ms; RSS after the
  probe 22.3–23.3 against 23.2–23.5 MiB, process CPU 0.22–0.23 against 0.22–0.25 s. Down leans about 0.05 ms slower
  in every run (the terminal explorer now builds the visible rows' list each frame); within the run-to-run spread elsewhere.
- Stripped executables: `lenz-code` +26.9 KB, `lenz-code-tui` −8.1 KB.

Both builds open the terminal explorer on this folder scrolled down to about `file_0945.rs` rather than at the top;
that predates the change and is left open. XDamage and PTY feedback are not physical display latency; RSS samples are
not GPU memory or leak proof. Native macOS and Windows remain unmeasured. Raw samples, the probes and the run script
are in ignored `perf-results/lenz-sql-16/`.

## Host profile for Lenz SQL's workspace — 2026-12-07

Lenz SQL now hosts Lenz Code's whole view; the hosted-pane seams below were removed again and `code-core` gained a
host profile (hidden commands and status items, SQL context and a marked range per file path). Baseline `a09ceac`
(the same binaries as below) against the ticket 12 tree, normal release profiles, three rounds in alternating order
(baseline first, candidate first, baseline first) of the same three collectors.

- GUI warm launch median of 20: baseline 158.6, 160.4, 158.7 ms; candidate 157.6, 158.3, 159.6 ms. Fresh-cache
  launch 158.7–159.7 against 157.1–158.7 ms. Ten tabs settled RSS 218.8–219.3 against 217.7–218.7 MiB.
- GUI edit 15.9 ms in every run; Undo 2.2–2.3 ms and Save 13.3–13.4 ms in both.
- TUI first content 12.9–14.8 against 13.6–14.7 ms; input first byte median 0.76–0.92 against 0.77–0.92 ms;
  stress median 0.84–0.91 against 0.86–0.89 ms; idle CPU 0 in both; settled RSS 54.7–55.7 against 53.2–54.9 MiB.
- No difference beyond the run-to-run spread. Stripped executables against the baseline: `lenz-code` +485 KiB,
  `lenz-code-tui` +525 KiB (the SQLite dialect, the host profile and the `code-tui` library target together).

Lenz SQL itself has no earlier baseline. Native macOS and Windows remain unmeasured. Raw samples are in ignored
`perf-results/lenz-sql-12/`.

## Editor seams for hosted panes — 2026-12-06

The GUI's per-pane frame building and paint moved out of `ReaderView::render` into `pane_frame` and `paint_pane`,
the TUI's source rows into `draw_source`, and `code-tui` became a library plus binary; `code-core` gained host-owned
buffers. Baseline `a09ceac` against the candidate `4241074` (painter-only intermediate `d8aa073`; review fixes
`85624d5` measured for launch only), normal release profiles, alternated on one machine:
`code-launch-bench.py --trials 20` (perf-probe build), `code-tui-bench.py --lines 100000 --rounds 30
--stress-seconds 10` and `code-editor-gui-bench.py --rounds 30`, three runs each, plus three more launch-only pairs.

- GUI warm launch to readable, median of 20: baseline 154.3–160.5 ms, candidate 158.7–168.9 ms, with paired
  differences +3.9, +9.7, +4.0, +2.1, +11.4, −1.8 ms, but those pairs always ran the baseline first. Four rounds in
  rotated order (baseline, `d8aa073`, `85624d5`) measured 157.8–164.0, 157.6–162.7 and 157.5–167.3 ms (medians
  159.7, 158.2 and 161.8), with per-round differences to the baseline of +0.7, +9.5, −0.8 and −2.2 ms for
  `85624d5`: inconclusive, ranges overlap. Fresh-cache launch also overlapped.
- Ten tabs settled RSS 219.3–220.8 MiB against 218.1–219.2 MiB; GUI edit 15.9 ms in every run. GUI Undo and Save
  latencies are bimodal in both builds (Undo about 2 or 10 ms, Save about 5 or 13 ms), so they show no difference.
- TUI first content 11.3–14.9 against 12.2–13.1 ms; input first byte median 0.71–0.86 against 0.57–0.64 ms; settled
  RSS 54.6–55.4 against 54.2–55.2 MiB; peak 62.8–63.4 against 62.1–65.3 MiB.
- Stripped executables: `lenz-code` +640 bytes, `lenz-code-tui` +9.7 KB.

XDamage and PTY feedback are not physical display latency; RSS samples are not GPU memory or leak proof. Native
macOS and Windows remain unmeasured. Raw samples are in ignored `perf-results/lenz-sql-01/`.

## Release 0.0.14 comparison layout — 2026-11-10

The combined candidate `efe382d` failed the existing normal-release 100k-line
view-build gate at 3.93 ms against 2.4 ms; isolated repetitions reproduced
3.67–5.25 ms. Allocating inline-range vectors only when changes need them reduced
work but still measured about 2.83–3.10 ms. Appending row iterators directly
improved isolated timings, but the second complete gate still measured 2.51 ms.
Reserving known uncollapsed row counts completed the fix (`86c6106`); collapsed
layouts retain their smaller capacity. Refinement tests verify inline ranges
appearing and being cleared. Budgets were not raised.

Three alternating normal-release process pairs measured median view construction
at **3.962 → 2.157 ms**. Scroll/layout **14.01 → 13.32 µs** had overlapping ranges.
Five warm GUI startup pairs measured first paint **215 → 202 ms**, settled RSS
**210.1 → 208.5 MiB** and peak RSS **423.0 → 420.2 MiB**. Six interaction pairs,
including three reversed-order confirmations, leave Find-scroll **49.71 → 52.42
ms** inconclusive: ranges overlap and paired differences vary in sign. Native
TUI sub-millisecond resize variation is also inconclusive; no universal input
speedup is claimed. TUIs were built independently without GUI features.

The clean final source `cc44113` passes full local CI, the normal-release gate
and workload version 7's **133 cases/394 metrics with no skipped workloads**.
Candidate mixed stress runs **60.027 seconds**, with 312.70 MiB settled RSS and
zero last-quarter growth, versus **60.005 seconds** and 315.18 MiB median RSS for
the retained baseline. These are combined-tree candidates, not a pristine
0.0.13 package comparison. Software-renderer RSS is not GPU allocation, and
XDamage/PTY feedback is not physical display latency or indefinite leak proof.

The [release validation report](research/release-0.0.14-validation.md) records
all frontend endpoints, collector/test-fixture repairs and coverage limits.
Raw samples, configuration, source/executable hashes, failed attempts and
process identities remain in `perf-results/release-0.0.14/`.

## Scrollbars with track marks — 2026-10-31

Every text pane in both apps gained an IntelliJ-style scrollbar: a thumb, a track that pages, and priority-merged
marks for problems, find matches and changes. The shared model places marks per track cell and classifies presses;
each core supplies its rows and marks. The baseline is the branch tip before the scrollbar work (`4f4e63b`), the
candidate `1ae4f46`; the candidate also carries one unrelated commit that only takes the integrated terminal's ANSI
colours from the theme. Both were built in release with the unchanged Cargo profiles, the baseline in a disposable
worktree with its own target, and measured alternately (ABBA order) on one machine. GUI collectors used a private
Xvfb display with software Vulkan; terminal collectors used owned pseudo-terminals.

**Regressed, then fixed: the Merge View, in both Diff adapters.** Four alternating pairs of `interaction-bench.py --scenario merge`
on the generated 100k-line three-way merge, with no overlap between builds: accept/undo first damage went from
4.3–5.4 ms to 31–34 ms per choice (Accept Ours alone stayed at 4.9→3.3 ms), page scrolling 8.6→13.9 ms and next
change 9.7→15.0 ms (per-run medians of 20 inputs). In the terminal, six launches per build of the merge case in
`tui-startup-bench.py` measured PageDown first PTY byte at 1.05→5.32 ms (per-launch medians 0.45–1.40 versus
5.09–5.47 ms), and the in-process `terminal_perf_merge` test measured a 100k merge frame at 0.67→4.14 ms and resize at
0.31→3.51 ms over three runs each. A sampling profile of the candidate's merge scenario puts `View::display_row` at
about two-fifths of the application's own CPU samples: each frame rebuilds each merge pane's marks, mapping every
block's start and end, and every find hit, to display rows, with nothing cached between frames. This contradicts the
spec's "cached until its inputs change" anti-goal.

**Fixed: mark rows cached in the Diff cores.** Each merge pane now keeps its blocks' (row, rows) and its find hits' rows
until the Result `version`, Base shown, the Scroll Mode, either view's layout stamp or the find's hit list changes; a
`View` takes a new process-wide stamp whenever its display rows, Scroll Mode or Unified change, and a find takes a new
id whenever its hits change. A frame then only assigns kinds (Conflict, Current, Modified, current find hit) to the
held rows and places them on the track. The Comparison keeps its find hits' rows the same way, and the Padded merge
layout (`segments()`, previously rebuilt for each pane's total and marks and each Padded scroll) is kept per Result
version. Rebuilding after a change maps the lines in order with one walk over the rows instead of a binary search
each; galloping from the previous line measured slower (100k merge frame after a change 2.1 ms against 1.0 ms), as
consecutive block bounds sit a few rows apart. Against the same baseline, alternating again: Merge View accept/undo
first damage 4.3–5.4→5.4–7.0 ms (from 31–34 ms), page scroll 8.6→9.7 ms and next change 9.7→10.8 ms (four pairs; the
collector's first-damage samples fall on steps about 1 ms apart, and every per-input median moved by one step); terminal
merge PageDown first PTY byte 1.24→1.35 ms (six launches each), in-process 100k merge frame 0.66→1.01 ms (every frame
there follows an accept, undo, redo or next change, so it includes the rebuild) and resize 0.28→0.36 ms (three runs);
two-way window find typing 13.8→13.9, next match 12.9→13.9 and scrolling with find open 15.3→16.1 ms (four pairs);
terminal long-line find render 0.023→0.086 ms. Lenz Code does not use these caches: its marks come from what its core
already holds (diagnostics, capped find matches, change blocks, bookmarks, the caret), and its 10,000-match find drew
in the same time as the baseline. Its window scroll CPU, re-measured alongside, read 7.94→8.13 s per 10 s (six pairs,
overlapping ranges, same cadence); the fixture shows only the caret mark, and a profile points at GPUI's bounds tree
insertions growing (the strip's track is painted before the pane's text), not at marks. That is left open.

**Inconclusive: painting the Lenz Code strip after the pane's text.** The hypothesis above was tested directly: the
strip's track, thumb and marks moved from before the pane's text to just after it (no text overlaps the strip, so
nothing else changes), against the same tree without the move, alternately in six pairs of the 10 s window scroll
probe. Process CPU per 10 s read 7.78 s (7.59–7.89) before and 7.80 s (7.42–8.00) after; the paired differences ran
from −0.17 to +0.23 s with a median of −0.04 s, and the frame cadence held (210–211 frames, 48.0 ms median interval)
in both. No gain outside noise, so the paint order was left as it was; the remaining Code scroll cost is unexplained.

**Small absolute slowdowns** (before the fix above). Two-way Diff window find phases on the generated 100k-line comparison rose by about
2 ms (find typing 12.8→15.0 ms, next match 12.9→15.0 ms, scrolling with find open 15.1→17.1 ms; four pairs), as find
hits become marks each frame. The terminal's long-line find render went 0.020→0.168 ms and its 100k-line scroll render
0.180→0.214 ms (three runs each). Lenz Code window scrolling, one line per frame for 10 s on a 100k-line file, kept the
same frame cadence (210 frames, median interval 48.02→48.01 ms, pinned by the software renderer), so process CPU is the
sensitive measure there: 7.74→7.99 s, about 1.2 ms more per frame (six pairs; soft wrap on: 7.74→7.96 s).

**Neutral.** Diff window startup (ten pairs; small 119.5→117.0 ms, merge 260.5→261.5 ms first paint) and settled
RSS within about 1 MiB; idle CPU after first paint stayed at zero. Process CPU over launch plus three seconds moved
in both directions between the first six pairs and the repeat (small +0.11 then −0.10 s; merge +0.22 then +0.11 s),
so only the merge case leans worse. Two-way Diff page scrolling 16.00→16.08 ms. Diff
terminal PTY first content 22.2→23.2 ms, focus-switch feedback 0.90→0.77 ms and settled RSS 52.4→53.5 MiB (five pairs).
Lenz Code window launch to readable 156.5→156.8 ms (warm, 60 launches each), ten-tab settled RSS 185.8→186.9 MiB, typing
feedback 2.25→2.25 ms per edit (three pairs of 30 cycles), and a 10,000-match find drawn in 30.65→30.75 ms (six pairs).
The Lenz Code terminal app's arrow and PageDown/PageUp stress feedback were 0.81→0.84 and 0.90→0.90 ms (three pairs).
Its settled RSS read 52.1→42.2 MiB; that drop is unexplained and is not claimed as an improvement.

Not covered: Lenz Code git-change marks (the fixtures are outside Git), scrolling with find open in Lenz Code,
physical-display latency, GPU memory, long-duration stress and native macOS. `tui-startup-bench.py` stops at its
images-4k case on both builds (it waits for `regions`; the generated fixture reports `1 region`), so the terminal
startup matrix ran from a retained copy of the collector with that marker relaxed. Raw samples, collector copies,
the profile, configuration and executable hashes are in ignored `perf-results/scrollbars/`.

## SQL metadata completion — 2026-10-29

DuckDB/SQLite metadata stores schema-qualified identifiers. Unqualified table resolution now falls back
to `main` only at table lookup sites, and FROM completion offers the corresponding short names. Visible
aliases remain exact, CTEs shadow the default table, and table functions do not pick up catalog-table
columns. PostgreSQL lookup is unchanged. Empty completion results no longer claim that metadata is
disconnected; the GUI chooser returns to the metadata controls, with Connect selected.

A first implementation duplicated the default-schema entries in the completion map. A release probe
with 512 tables × 16 columns, 300 qualified-column completions and exact 16-column assertions took
542→1,141 ms; that implementation was rejected. Table-only fallback retains the original map. Four
initial alternating pairs were noisy; ten additional alternating pairs measured medians of
551.712→558.405 ms per 300 operations (1.84→1.86 ms each), with paired differences in both directions
and overlapping ranges (baseline 545.616–630.980 ms, candidate 539.719–626.452 ms). The original doubling
did not recur. Per-process peak RSS ranges overlapped at approximately 15–17 MiB; this is neither a
settled-memory measurement nor leak proof. Raw samples, probe source, source descriptions, executable
hashes and the rejected candidate are in ignored `perf-results/sql-connect/`.

Core regressions cover disconnected/connected empty results, quoted names, schema isolation, CTEs,
visible aliases and table functions. The GPUI chooser-to-Connect click test uses a disposable tool fixture;
a real DuckDB session test on a disposable copy of the reported SQLite backup loads 31 relations and
completes an unqualified table while preserving database and SQL bytes. No benchmark instrumentation
remains in product source. This targeted workload does not remeasure startup, physical GUI/terminal
presentation or sustained stress; native macOS remains unverified.

## Explorer commands and file clipboard — 2026-10-29

Explorer names, absolute/project-relative paths, saved-byte Copy/Paste and Git history use shared commands in both
adapters. Copies stream through a 64 KiB buffer into a private staging folder and publish without overwriting;
cancellation, source changes, collisions, symlinks, special files and excessive depth have focused checks.
Desktop file copying uses Linux's `wl-copy` or `xclip`; ordinary text keeps GPUI/OSC 52. A process-wide request
identity and cancellable worker gate order clipboard work across windows. Adapters validate at the actual output
sink, including inactive terminal views, and acknowledge deferred text before graceful close. Missing workers
refuse blocking operations. No extra worker pool or Cargo dependency was added.

Private Wayland light/dark checks passed for actual filename/path clipboard data, file MIME with escaped names,
exact CRLF/UTF-8 tree Paste and Nautilus file-manager Paste. A native 32-file, 32 MiB folder copy passed every SHA-256
comparison; sampled process RSS changed from 193,800 to 194,072 KiB during the request. Its 0.347 s observed completion
includes keyboard-injection delays and polling, not isolated copy time. Native context menus passed normal/narrow
End/Up/dismissal checks. File and directory history launched the actual Diff executable and left the fixture
repository clean. Scoped history tests also retain staged/unstaged changes that cancel against HEAD after Refresh.

An initial history probe exposed pinned GPUI's missing-keymap panic while its temporary virtual keyboard exited.
Keeping the keyboard that delivered Return alive through the child window corrected the fixture: the trace shows
keymap, enter, then modifiers, and both native history launches pass. No dependency workaround was added; this does
not establish correctness during physical keyboard removal. Initial gate attempts also caught stale catalog/menu
expectations and a 200-scroll test budget that needed 203 steps after adding commands; it now derives the budget
from the current collection. The complete local gate passes with unchanged panic-site budgets.

Three quiet alternating release GUI pairs ran 30 Enter/Undo cycles on 10,000-line Rust fixtures. Median process CPU
was 5.21→5.21 s over about 3.46 s of input; observed mapping 320.03→317.22 ms and typing-to-saved-file feedback
841.30→840.87 ms. Settled/peak RSS medians were 195,772/199,048→195,316/199,132 KiB. Mapping is not content readiness;
feedback includes injected key delays. Three full terminal pairs each ran 30 inputs and roughly ten seconds of stress;
median stress key-to-first-PTY-byte was 0.722→0.693 ms, idle output/CPU remained zero, and settled/peak RSS medians
were 19.219/19.484→19.398/19.398 MiB. A small initial startup/arrow-key timing difference was inconclusive. Eight
additional balanced pairs (after one warmup pair) measured first filename/content at 4.578/5.665→4.167/5.573 ms and
median arrow-key first-byte feedback at 0.659→0.651 ms; the initial difference did not reproduce. A one-off probe
attempt accidentally hashed the binary inside its timing interval and was discarded, with its output retained.

The terminal baseline was rebuilt from `5157367` in a disposable worktree with its own on-disk target, reflinked
unchanged dependencies and an explicit clean/rebuild of all workspace dependencies; its artifacts and build logs
were retained before cleaning and removing that worktree. Raw samples, failed attempts, fixture/helper identities
and source/executable hashes are under `perf-results/explorer-actions/` and `perf-results/wayland-editing/`.
No material repeatable regression appeared in these matched short workloads. Physical display/terminal latency,
long-session stress, real X11 file-manager paste, native macOS and GPU-memory/leak bounds remain unverified.

## Editor polish — 2026-10-28

Typing previously dropped all lexical colours until the next parse. The editor now retains one prior syntax arena
and snapshot, with surviving unchanged byte intervals; inserted and replaced bytes wait for fresh colours, and
semantic navigation and modifiers remain current-only. A release component probe after 512 disjoint edits measured 0.166 ms
for 60 rows of mapped lexical lookup, versus 0.00655 ms for direct current syntax. The interval map occupied
12 KiB, alongside 1,040,016 bytes of retained syntax and 420,679 bytes of snapshot storage in that fixture.
Accepting a current parse releases the fallback; restored adjacent intervals coalesce. The byte-identity oracle
also covers crossing deletions and inserted gaps. These figures exclude adapters and display latency.

The first full-document completion popup prototype shaped on the UI thread. A development test exposed a
22.29-second render for a 100,000-character line in a 180 px window; that approach was rejected before delivery.
Popup layout now uses background work with preview/source/width/theme identity, cancellation between bounded
shaping chunks, cached glyph-position lookup, and grapheme-safe wrapping. One oversized grapheme remains atomic
and can exceed the usual 4 KiB chunk; cancellation is checked around it. Table cells wrap in documentation
popups; ordinary Markdown preview retains its existing layout. The GPUI test platform uses a no-op text system,
so its feedback/completion timings establish orchestration only, not native font cost or display latency.

An owned X11 native-font probe then checked the same 22,718-byte Unicode corpus three times at 64/180/320 px:
completed layout medians were 26.29/15.72/15.45 ms. Native row widths and full grapheme/content preservation
passed, including the one-oversized-grapheme exception. Ten concurrent foreground-shaping trials measured
0.014–0.043 ms; cancellation-to-join was 0.49–0.92 ms. These are text-system calls, not display timings.
The production Wayland executable also passed light/dark file/tree/typing workflows and full documentation
scrolling, including a 100,000-character entry and narrow popups, on a private software-rendered display.

Three alternating release pairs ran 30 Enter/Undo cycles on an owned 10,000-line source fixture, about 3.46 s
of active input per sample, with saved-byte assertions. Median observed mapping was 320.1→319.6 ms; settled
RSS 197,200→197,596 KiB and peak RSS 203,720→203,800 KiB. Burst process CPU was 5.10→5.09 s. The roughly
843→841 ms typing-to-saved-file observation includes injected keyboard delays and is not physical input latency.
No reproducible material regression appeared in these short matched workloads; long-duration stress is unverified.

Raw regression, component and release/native evidence is retained under `perf-results/editor-polish/`, including
source/executable identities and unsuccessful attempts. Native macOS and physical-terminal display behaviour
remain unverified; short native workloads do not establish a long-session leak bound or GPU-memory use.

## Inline diagnostics and explorer error styling — 2026-10-28

Visible source lines now use one exact-version, severity-ranked diagnostic summary. Messages are bounded at
160 Unicode scalars and painted separately from source text, selection, native input and scroll extents. Empty
or absent diagnostics return before extra GUI layout traversal. File/folder names remain literal; errors use red
names and a separate standard bullet, independently of dirty/Git indicators and icon fonts.

The reported Java `[1,2,3];` was detected and underlined by the previous executable on an owned full-file copy,
and after native typing before F8. The user also confirmed F8 revealed its underline. No parser or scheduler fix
was warranted; inline text improves visibility. Tests verify exact source/presentation identities and actual
underline rectangles, severity grouping, UTF-8/EOF anchors, wrapping/folding/sticky rows, narrow layouts and unchanged
Copy/Save bytes. The full local gate and private Wayland light/dark checks pass. A new tree test initially raced
Git status; it now waits for the actual Modified row and passes ten repeated checks without changing timeouts.

Three alternating release pairs per corpus ran 30 native Enter/Undo cycles on 10,000-line Rust fixtures, once
without findings and once with a visible syntax error. Clean median process CPU was 5.00→5.01 s over 3.46 s of
input; error-present CPU was 5.04→5.05 s. Window mapping was 296.9→298.1 ms and 297.4→303.6 ms, respectively;
the collector's window observation is not content/display readiness. Observed typing-to-saved-file feedback was
839.33→839.95 ms and 839.57→839.43 ms, including injected key delays and polling. Clean settled/peak RSS medians
were 196,540/200,888→198,092/202,740 KiB; with errors they were 197,516/201,480→198,076/202,496 KiB.
No material CPU or feedback regression appeared in these short samples; RSS is not GPU allocation or leak proof.
Raw samples, executable/source identities and failed attempts remain in `perf-results/inline-diagnostics/` and
`perf-results/editor-problems/`. Native macOS, physical terminals and long-duration stress remain unverified.

## Data editor and syntax checks — 2026-10-28

The remaining Java flicker came from dropping semantic colours while keeping lexical colours. One prior semantic
payload now follows surviving byte intervals until current tokens arrive; modified token fragments borrow no
colour. Modifiers, navigation and underlines still require current results. A release Java component probe after
512 disjoint edits measured a median 0.471 ms for combined mapped colour lookup over 60 rows, versus 0.061 ms
with current lexical/semantic data. Both maps occupied 24 KiB; this fixture retained 160,000 token bytes,
560,016 syntax bytes and 482,598 snapshot-storage bytes. This is a different corpus from the earlier lexical-only
probe, and excludes frontend shaping, painting and display latency.

Explicit project syntax checking uses the captured inventory and one background file continuation at a time.
Five 1,024-file XML scans completed in 35.0–41.1 ms, with exact finding, no-server and unchanged-file assertions.
RSS settled at 19.64–19.77 MiB after scans and 19.86 MiB after 5.03 seconds of scan/cancel stress. A 48-row
file/folder-count helper batch measured 1.21 ms with 1,024 known error paths and 0.0021 ms without reports;
this changes data volume, not code, and does not measure adapter rendering. Only an explicit action scans files.

The XML validator/highlighter/folder processed 800,014 bytes in a median 20.99 ms across six samples. A
five-second loop completed 386 parses with correctness assertions. Two parser-limit attempts were insufficient:
the dependency bypasses attribute limits for general entities and expansion limits for parameter entities.
Internal declarations now produce an informational validation limit before reaching that expander, while
highlighting/folding remain available. External entities are never resolved. Small internal entities are therefore
also outside validation; an expanded-data limit is not evidence of malformed XML.

The first sorted CSV projection accidentally retained the larger sort-key allocation as its row-index vector
(6,399,968 bytes for 199,999 indices). Keeping compact indices reduced it to 1,600,000 bytes. The final 200,000-record,
6,177,761-byte component fixture measured median parse/filter/sort times of 3.55/1.08/16.98 ms; column move/drop
assembly was 2.44/1.86 ms, and decoding 60 × 3 visible cells was 0.0048 ms. A 10.000-second loop completed 219,587
500-row edit/Undo cycles with byte assertions; RSS samples settled at 69.26 MiB while the large projection remained
owned. These are candidate-only component measurements, without rendering or storage throughput. Cell edits use narrow
source ranges; whole-column changes are assembled off-thread into one undoable source edit, preserving raw fields
and line endings. Filters and sorting are view state. Parser, scan, native and failed-attempt evidence lives under
`perf-results/data-editor/`; benchmarks use disposable fixtures and private Linux displays. Short workloads do not
establish long-session leak freedom, physical display pacing or hardware GPU allocation.

The final full local gate passed, including GUI/TUI adapters and unchanged panic-site budgets. Private native
Wayland light/dark replays passed XML errors, explicit unopened-file scanning, identical unchanged Java pixels while
semantic tokens waited, CSV inline editing, column moves, Save/Undo bytes and narrow layouts. Native testing caught
and repaired a table-mode Undo key that the initial GUI test had not asserted; its regression now checks exact
content after Save for Undo and both Redo bindings. Clean-file checking no longer changes tab widths; only known
errors receive a pending badge. Manual tab-strip scrolling remains independent of selected files, with activation
and ordinary resizing revealing the selected tab.

Three alternating production pairs ran 30 Enter/Undo cycles on the same owned 10,000-line Rust fixture. Median
window mapping was 317.6→298.3 ms, burst process CPU 4.91→4.82 s over about 3.46 s of input, and observed
typing-to-saved-file feedback 839.36→839.84 ms. Settled RSS was 197,456→197,916 KiB and peak RSS
202,720→204,104 KiB; both ranges overlap across repetitions. No material CPU or feedback regression appeared in
these short samples. Mapping is not content readiness; injected keyboard delays and file polling are included in
the save observation. Native macOS, physical terminals and long-duration stress remain unverified.

## 2026-10-24 dev profile and build output

Long sessions filled the disk: one worktree's `target/` reached 213G, 148G of it
`debug/`. Each worktree's target only grows (Cargo collects no build artifacts),
and evidence kept under `target/perf/` made `cargo clean` unsafe.

Method: `scripts/ci-local.sh`'s cargo steps with tests compile-only, each variant in a
fresh on-disk target, then edit loops (`touch crates/content/src/lib.rs` or
`crates/code-gui/src/lib.rs`, rebuild). Source `d17b3b4`, rustc 1.99.1 on Linux (LLD
already the default linker). One cold sample per variant; the core edit loop ran twice.
"Disk" is the filesystem's used-bytes delta over all dev steps, release steps excluded;
`du` overstates it on a compressing filesystem.

| Dev profile | Cold workspace tests | Core edit | Leaf edit | Disk (MiB) |
|---|---|---|---|---|
| none (full debug info) | 145 s | 179–204 s | 9.2 s | 15,156 |
| **kept:** line tables, dependencies none | 90 s | 5.0–5.5 s | 3.9 s | 6,500 |
| full for workspace crates, dependencies none | 96 s | 8.9–16.1 s | 4.8 s | 8,143 |

The core edit relinks every test binary at once. With full debug info the 52 test
executables totalled 14.3 GB (up to 813 MB each); a repeat sampled 26 concurrent
`ld.lld` holding 37.6 GiB (242 s), against 12 holding 4.1 GiB with the kept profile.

- **Rejected: a target shared between worktrees** (`CARGO_TARGET_DIR` or `build.build-dir`).
  Workspace crates are keyed by relative path and judged fresh by mtime: after a
  second worktree built into the first's target, the first compiled nothing and its
  `code-tui` test binary lacked a test only the first has.
- **Rejected: `CARGO_BUILD_JOBS=4`.** With the kept profile it cost 111 s cold (90 s) and
  6.5–7.9 s per core edit (5.0–5.5 s); its reason, link memory, is gone.
- **Inconclusive, now cheap:** `CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0` in a warm
  target rebuilt only the 9 workspace crates (15.8 s, +521 MiB) and did not thrash
  when alternated; with full dependency debug info it duplicated every dependency.
- Feature variants (`gui-test`, `test-support`) recompile ~100 units and alternate
  without rebuilding; their cost was the relinked debug info.
- Not tried: sccache (handoff evidence unproven), mold/wild, `split-debuginfo`, fewer
  integration-test binaries. Release, dist and benchmark builds are unchanged; native
  macOS is unverified. Raw logs, timings and drivers: `perf-results/build-profile-20261024/`.

## 2026-10-21 final release validation

The full Linux suite passed 133 cases and 394 metrics, alongside local CI,
absolute performance gates, ten real language-server lifecycle checks and live
Ruby dependency navigation in both adapters. Fresh paired runs measured Reader
wheel feedback at 26.00→26.01 ms and overflow recovery on Discourse at
6.79→0.95 seconds. Three-minute core stress completed 32,380 iterations and 647
external rewrites; sampled RSS windows stayed between 56.20 and 57.04 MiB.

The earlier Reader GUI startup difference did not recur in six fresh pairs
(158.13→159.41 ms), and paired Diff launches did not reproduce the larger
differences against historical measurements. Small timing/RSS differences on
this shared host remain inconclusive; saved local declarations still do not
remove Ruby's initial 12–13-second server indexing.

Two failed collectors needed corrections. Xvfb's fragmented display-number
write caused 8 failures in 150 starts when readers closed before the newline;
the shared bounded readiness reader passed all 150 repeats without retries.
Reader TUI's obsolete title oracle was replaced by filename feedback and its
schema advanced to 2; the real source-content endpoint is unchanged. These are
collector fixes, with no application Rust/Cargo changes in this pass.

See [release validation](release-validation.md) for complete paired measurements,
actual stress durations, failed attempts, limits and reproduction. Raw samples,
identities and drivers are under `target/perf/release-check-20261021/`. Native
macOS, hardware rendering and distribution packaging remain unverified here.

## 2026-10-18 Reader toolbar and status

Reader now follows Diff's separate toolbar/tab layout in both adapters. Shared
core helpers provide commands, brief status, position and complete details;
adapters retain their pixel/cell layout. Brief status excludes routine provider
memory samples, the GUI paints each footer segment once, and terminal independent
views no longer cover status with view-switching text. Full details are captured
on request, so background changes cannot move the text while it is being read.

The complete local gate and production dark/light, narrow/tiny, clipboard and
modal-isolation replays passed. Sixty-second status cycles showed bounded sampled
RSS and unchanged source/configuration bytes. Two alternating release comparisons
found timing differences within pair variation. GUI initial sampled RSS rose
0.6–1.4 MiB, while both 15-second sustained comparisons settled below the saved
baseline; this distinction remains explicit in the report. The first native GUI
OCR oracle missed a visible Actions tab and was narrowed to the relevant tab;
the failed run was retained. No source changes were needed after visual review.
See [Reader chrome measurements](code/performance.md#reader-chrome-parity-2026-10-18)
for raw samples, identities, limits and the unverified native OS chooser/macOS
and hardware-rendering cases.

## 2026-10-18 Reader theme chooser parity

Reader now uses a shared ephemeral preview command for the same chooser behavior
as Diff. Navigation previews, Enter/click commits, and Escape/outside click
restores the latest committed theme. The palette changes without copying a
source document or saving a preview. Theme registry refreshes retain the
highlighted ID. Change theme is a direct GUI app-menu item and an application
command in the TUI, outside View.

Actual GUI and TUI input tests first reproduced the absent preview; the complete
local gate then passed with the fix. Real production input checks covered current
selection, header/wheel isolation, commit/cancel and tiny layouts, including
60-second preview/cancel exercises with unchanged source/config bytes. The
initial GUI collector's log-close error was corrected and its unsuccessful run
retained. See [Reader theme measurements](code/performance.md#theme-chooser-parity-2026-10-18)
for alternating timing, memory, raw evidence and limits. Native macOS and hardware
rendering remain unverified.

## 2026-10-18 dependency refresh

The audit found 13 outdated registry dependencies and a GPUI tag update. Both
GPUI references now use Zed v1.24.2 with the same pinned upstream patches.
Compatible transitive refreshes reduce the lockfile from 821 to 783 entries.

| Experiment | Evidence and outcome |
|---|---|
| Keep the old theme parser after upgrading TOML | Rejected: the existing custom-theme test failed because `Value::from_str` now parses a value. `toml::from_str` reads the whole document; all 19 selected theme tests passed. |
| Rely on GPUI to enable resvg's raster support | Rejected: the embedded-PNG SVG test rendered transparent pixels after the renderer versions separated. Both GUI adapters now enable `raster-images` explicitly; the same test passed. Standalone TUIs retain their existing feature scope. |
| Reuse XZ fixture generation without feature changes | Rejected at compilation: lzma-rust2 0.23 gates its encoder separately. Enable it only for tests; production decoding and archive validation remain unchanged. |
| Production Reader input/resource checks | Passed in light/dark appearances, including Recent wheel/Enter, exact copied Unicode, caret arrows, tiny resizes, unchanged fixture hashes and terminal restoration. Short stress samples remained bounded; they do not prove long-session leak freedom. |
| Full-suite screening outliers | Both suites passed 75 cases/394 metrics. Adjacent repeats did not reproduce the merge-startup or small-GUI/Reader memory increases. Raw observations remain available rather than replacing them with only the favorable repeats. |
| 4K blend microbenchmark | Reproduced 34.12→41.20 ms in test executables. Disassembly shows changed compiler output, with the opposite layout change in production; the precise timing mechanism remains unresolved. Three production image pairs instead improved onion feedback 93.32→79.21 ms with comparable memory. Retain the blend code and document the slower test result; no product regression was reproduced in this path. |

See the [dependency refresh measurements](performance.md#dependency-refresh-2026-10-18)
for versions, verification, workload boundaries and raw evidence locations.

## 2026-10-17 bottom commit panel

The Focus commit panel now spans the bottom in both adapters and can be hidden
completely. Alternating release measurements found comparable startup, scrolling,
and Find feedback when controlling the displayed content. Sequential page inputs
reached the end earlier in the old layout; search caret movement also selected
different folded/expanded regions because the viewport height changed. Both
confounded observations remain in the evidence. A trial caching panel height once
per frame did not help and was reverted. See the [panel verification report](commit-panel-performance.md)
for measurements, short stress runs, correctness checks, and unverified platforms.

The hardware follow-up used an owned headless compositor with RADV Vulkan and
verified application graphics-engine activity. Fifteen-minute GUI runs completed
688 rounds per build; TUI runs completed 2,584/2,592. GPU allocations plateaued at
the same levels; GUI final-quarter RSS grew by 0.25 MiB in both builds and TUI
final-quarter RSS was flat. Hardware log first paint measured 137→134 ms in eight
alternating pairs. No product optimization was needed. Xvfb's hardware-ICD trial
was excluded because it fell back to CPU rendering. Detailed results and the
different framebuffer-polling feedback endpoint are in the
[follow-up report](commit-panel-performance.md#hardware-gpu-and-15-minute-follow-up).

## 2026-10-13 archives as folders and Folder Summary

Quick suite (`perf-suite.py --profile quick`, one run, Linux, rustc 1.99.0) on `main` (`12b682b`) against the branch, then repeated alternating pairs for the outliers. Raw results were kept only in the session scratchpad.

| Change | Evidence | Status |
|---|---|---|
| Archive readers (zip with deflate, deflate64, bzip2, lzma and xz; tar with gzip, bzip2, xz and zstd), all pure Rust | Stripped `lenz-tui` 40.70 → 41.41 MB (`.text` +0.5 MB). Every terminal process +0.7–0.9 MiB RSS (`tui/pty/settled-rss` 10.9 → 11.7 MiB; large workloads under 1%). `/proc` split: anonymous +36 kB, file-backed code +0.93 MiB. Page attribution: about 130 kB of resident archive code (lzma 68, zip 40, zstd 16 kB) faulted in next to hot code; the rest is existing core/std/lenz code spread over more pages by the new layout | **Kept; the maintainer accepted the cost.** Clean, shared, reclaimable code pages, not heap. Revisit with symbol ordering, or by dropping rare zip codecs (deflate64, bzip2, lzma/xz inside zip), if baseline RSS matters more. |
| Speed of existing workloads | Quick-run outliers did not reproduce in alternating pairs: `tui/scroll-render-100k` base 0.305–0.307 ms vs branch 0.269–0.307 ms (3 pairs); `tui/merge/render-100k` 0.876–0.884 vs 0.864–0.906 ms; PTY `history-filter` 0.22–0.28 vs 0.18–0.28 ms and `view-switch` 2.01–2.30 vs 2.04–2.09 ms (2 pairs). `resize-first-byte` already ranged 0.09–0.64 ms within the base run | **No reproducible regression.** |
| Change Set load and Files rows | Non-archive sets add one file-name suffix check per Comparison; `Folders::rows` keeps the 10k-file navigator workload (`tui/chrome`) within noise | **Kept.** Archive loads read each changed archive whole (≤ 512 MiB) and decompress tar streams to fingerprint members; no large-archive workload exists yet. |
| Folder Summary counts | Counted on the shared document worker, 8 files per batch, keyboard rows first, cancelled on close or a new Change Set; at most two decompressed tar streams of ≤ 64 MiB are kept for member reads | **Kept**; not benchmarked. A workload with thousands of members is the next measurement. |

## 2026-10-11 code review fixes

| Change | Evidence | Status |
|---|---|---|
| Unified and padded frames visit only the visible rows of a long unchanged or changed run | `view_model_perf` (release, 100k lines): Unified scroll + frame 0.0007 ms; Shared 0.0077 ms both before and after (three runs each) | **Kept.** Shared mode sits near its 0.008 ms budget in both builds; the idle recheck on 2026-10-11 measured 0.0076 ms (`7a29bfa`) and 0.0077 ms (release), so it is the machine, not a regression. The 100k view-model build measured 0.75 → 0.83–0.94 ms in the same pairs, inside its 1.2 ms budget. |
| Commit messages cut at 16 KiB for the Focus message panel, which both frontends re-wrap while drawing | Bounds the per-frame wrap; `a_huge_message_is_cut_for_the_panel` | **Kept.** A wrap cache keyed by width and message remains the upgrade if long ranges show in profiles. |
| Back/Forward reads HEAD from the loaded refs | No `git rev-parse` per step once refs are loaded; startup restore still asks git | **Kept.** |
| GUI wheel during Markdown shaping drops the turn instead of shaping on the UI thread | Clicks and keys still build synchronously so they land | **Kept**; not measured. |

## 2026-10-10 TUI About logo clarity

Native Ghostty inspection, lifecycle checks and five alternating PTY pairs were
recorded. A saturation-only
adjustment was unsuccessful and removed. Reusing the existing graphics transport
for the GUI's 96×96 PNG is kept: the maintainer accepted about 0.3 ms extra per opening
and 0.6 MiB more process RSS for the detail. The cell fallback remains for other
terminals; physical display latency, macOS and long stress remain unverified.

GUI work used a private 1600×1000 Xvfb display with software rendering. Reproduce new trials with [the benchmark suite](benchmarking.md).

## 2026-10-17 incremental repository loading and PR reading

Linux release builds, same machine, shared-core fixture with 5,001 branches and 25 worktrees; medians of six session openings. The original executable was retained before product edits, along with source/executable identity and raw samples. These measure core readiness, not painting or GitHub latency.

| Measurement | Before | After |
|---|---:|---:|
| First comparison ready | 113.7 ms | 10.2 ms |
| First branch batch available | 105.2 ms | 34.8 ms |
| Full local inventory settled | 116.8 ms | 97.9 ms |
| Settled test-process RSS | 12.16 MiB | 10.76 MiB |
| Retained local branches | 5,001 | 20 |

| Experiment | Outcome |
|---|---|
| Read the first 20 branches before worktree status, then complete other metadata independently; separate local, inventory, GitHub API and PR fetch workers | **Kept.** Comparisons no longer queue behind inventory or network calls. Workers are reused; superseded inboxes and request tokens reject obsolete work. PR-ref cleanup stays on the fetch worker so it follows in-flight fetches. |
| Re-read the same branch batch while completing metadata | **Rejected.** The first version settled around 135 ms versus 117 ms before. Removing the duplicate scan brought completion below the baseline. |
| Page local branches, remote refs and PRs in batches of about 20 | **Kept.** Local filtering can request the full inventory; PR filtering covers loaded requests. `gh pr list` has no offset, so another PR batch refetches a larger prefix. |
| Shape a PR description synchronously during render | **Rejected.** Native formatting now runs on the background executor with source, width, theme, font and request identity checks; provisional content remains available. |
| Reuse the Markdown parser, reading style and native glyph shaping for PR prose and code | **Kept.** The final release test's 35,255-byte description prepares its render in 1.49–1.69 ms; formatting completes in 39.1 ms cold and 4.99–5.11 ms warm in the background. Cached render preparation is 0.020–0.023 ms. These are native-text test measurements, excluding canvas paint and physical presentation; absolute process RSS was 78.1 MiB, not a leak or baseline-memory claim. |
| Group the on-demand PR Markdown and cached page builders with `#[cold]` | **Kept.** Warmed, same-filesystem plain-TUI RSS overlaps at 10.6–10.8 MiB. Without the hints, the changed binary retained about 1.4 MiB more executable pages. Anonymous memory and thread counts were unchanged. Marking only the Markdown builder fixed plain comparisons; grouping the cached builders also removed a consistent extra 1 MiB in the conflict workflow and a 0.6 ms second-view slowdown. Final paired conflict RSS was 11.93 → 11.76 MiB; second-view timing moved in both directions. A temporary `MADV_RANDOM` diagnostic isolated executable fault-around; no preload, allocator or system configuration ships with the change. |

The full Linux suite collected 133 passing cases and 394 metrics, including a 10-second sustained mixed workload and three repetitions of the GUI interaction scenarios on a private software-rendered display. Its final comparison guard held the baseline's earlier "running" status; a separate post-collection comparison verified the completed baseline and matching configuration without changing either raw report. Evidence remains under `target/perf/2026-10-17-repository-{before-frozen,after,ux}`.

Three alternating, same-filesystem pairs did not reproduce the original search, blame and annotation outliers: Change Set search 5.07 → 4.83 ms, blame readiness 3.82 → 4.00 ms and annotation application 0.0449 → 0.0467 ms. The engine and content-test executables were byte-identical before and after, so their timing differences cannot be attributed to product edits. Initial TUI RSS comparisons also mixed a saved executable on tmpfs with a candidate on btrfs; the same-filesystem measurements and page attribution supersede those residency comparisons.

Final GUI startup pairs (three alternating pairs, warmed binaries on btrfs) measured first paint at 133 → 136 ms for the repository, 143 → 143 ms for Windows-1252, and 140 → 141 ms for Unicode. Fresh application-cache merge loading was 146 → 148 ms. Startup CPU medians were about 0.05–0.07 seconds higher on the small fixtures, with overlapping repository sample ranges. Repository settled GUI RSS consistently rose from 200.8 to 208.3 MiB. A separate settled `smaps` pair attributed about 6 MiB to one additional shared `memfd` mapping whose size matches a 1536×1000 RGBA window buffer; another roughly 1 MiB was heap and executable residency. This is software-rendered process residency, not measured hardware GPU memory or proof of a leak. **Accepted by the maintainer after checking the changes on Linux.** The TUI placement improvements and core startup gains do not erase this GUI cost.

Correctness checks cover load-more input in both adapters, remote paging, filtering unloaded branches, refresh during startup, slow GitHub listing alongside local navigation and PR opening, stale PR cancellation, persistent loading feedback, native link hit testing, Unicode/tab copying, End navigation and narrow layouts. PR tables retain compact text separators; images remain linked placeholders, and the timeline does not expose the file Preview's callout/image controls. Native macOS and live GitHub timing remain unverified.

## Kept: remove work and retain less

| Technique | Evidence / result | Trade-off and when to revisit |
| --- | --- | --- |
| Do not load/diff/highlight the hidden two-way comparison underneath a standalone merge; initialize Base syntax when shown | Part of `80ca1da`; large merge first paint 387 → 276 ms and three-second RSS 1341 → 469 MiB for the combined first pass | First opening of Base can require preparation. Revisit if Base visibility becomes the default or startup flow changes. |
| Materialize compact syntax spans, release syntax trees, reuse one parser worker | 100,009 Rust lines retain 5.2 MiB; visible 60-line span copies about 1.7 µs | More work before colors appear. Large multi-pane merge syntax finished roughly two seconds after text/diff first paint. Reassess for interactive editing, where retaining an incremental tree may pay for itself. |
| Delay large-file syntax until after first paint; cancel hidden/obsolete jobs and reject stale completions | Lower startup contention and redundant work; visible final syntax checked in screenshots | Cancellation is cooperative. Keep document identity/generation checks even if scheduling changes. Measure readiness separately from first paint. |
| Restrict per-frame processing to visible lines; binary-search block ownership instead of rebuilding full-file maps; retain line maps in layout | View-model scroll/layout around 7 µs; large allocations removed from repaint | The model timing excludes GPUI rendering. Preserve folded/independent/padded coordinate behavior when changing range lookup. |
| Move repository title Git queries out of repaint and refresh on activation | Removes a subprocess from a frequent render path | Labels can be briefly stale until background refresh completes. Revisit with explicit repository change notifications. |
| Bound reloadable document/diff caches by estimated 128 MiB / eight files | Reduces retained document data; active document remains pinned | This is not a process RAM cap. Revisit the estimate against actual residency, and retain undo/merge choices across eviction. |
| Store inverse patches instead of whole-file two-way undo snapshots (`f68feba`) | Ten one-character edits to a 100k-line file retain ten bytes of undo text plus metadata | Undo/redo reconstructs text when used and checks a full-version fingerprint. Preserve normalized CRLF/BOM behavior and stale-version refusal. This does not implement applied-block visibility/selective undo. |

The first-pass improvements were measured as a combined change. Do not attribute its entire startup or RSS improvement to any individual row.

## Kept: cheaper search and document switching

Search (`8c22c39`) uses an ASCII fast path, retains the existing Unicode fallback, produces match ranges lazily, and stops repository search at 10,000 hits. A common hit cap previously limited only output, after the expensive scan/allocation had already happened. Matching 100k lines fell from 42–49 to 4–8 ms; capped repository search from 150 to 3.6 ms.

Paint now looks up only visible rows' matches and excludes spans beyond the displayed prefix of a very long line. Full-text counts/navigation are retained. Long-line repaint with many matches fell from 50–51 to approximately 16 ms; initial query feedback also improved. Revisit long-line handling if horizontal display truncation is removed. Unicode lowercasing, expansion and byte offsets have regression coverage; an ASCII optimization must never accidentally replace those semantics.

Document loading/diff/refinement (`f3e4d98`) reuses one worker rather than distributing large temporary allocations among general-pool threads. Queued stale work is skipped, and diff deadlines hold weak references instead of extending evicted documents' lifetimes. Twelve comparisons / 88 switches fell from 1539 MiB peak and 1289 MiB settled to about 484 MiB. A separate 242-switch run settled around 475 MiB without the former upward trend.

This worker deliberately serializes document computation. A very expensive in-flight job can delay a newer one even when queued work is discarded. Reevaluate on slower machines, concurrent windows, and pathological diffs; measure content readiness as well as early loading feedback. Adding workers can improve concurrency but also multiplies retained allocator arenas and peak memory. No global allocator tuning was shipped.

## Kept: release renderer resources and accelerate blending

Image improvements (`76d846c`):

- Explicitly evict retired image textures from GPUI's atlas when changing files or replacing a blend/crisp enlargement. Dropping the CPU `Arc<RenderImage>` did not remove the corresponding renderer allocation. Six 4K comparisons settled at 2235 MiB before and 763 MiB after.
- Build the difference render texture only when Difference mode is first used. Startup for two 4K PNGs improved from 347 to 303 ms and 829 to 765 MiB. First entering Difference mode now pays that upload cost (about 74 ms in this environment).
- Borrow decoded pixels when computing differences, removing copies of both image sides.
- For equal-size images with at least 64 KiB of RGBA pixels, compute the 65,536 possible old/new channel-pair outputs once for each opacity and then perform table lookups. This preserves the existing floating-point rounding, including alpha. Blend computation improved from 151 to 32–36 ms. Small and unequal-size images retain the original path.

Channel lookup trades about 64 KiB of temporary table storage and setup work for less repeated arithmetic. Verify small-image crossover, memory bandwidth and unequal dimensions on other CPUs before expanding it. Regression tests exhaust all channel pairs at five binary-exact opacities using an independent integer-rounding oracle.

The CPU improvement did not eliminate display cost: 4K opacity feedback remained approximately 115 ms (previously 233–249 ms) under software rendering. An active image using every mode can still occupy about 1 GiB there. Native GPU measurements are needed before choosing the next image optimization.

## Rejected, insufficient, or superseded experiments

| Attempt | Observation | Decision / reevaluation trigger |
| --- | --- | --- |
| Rely on cache eviction alone while document work uses the general pool | Live cached objects were bounded, but repeated browsing still reached about 1.5 GiB RSS. Heap profiling recorded roughly 51 million allocations in the switching sequence. Multiple threads' allocation peaks remained resident. | Insufficient. Reuse the document worker and remove strong timeout references. Revisit pool sizing only with measured multi-window throughput and residency. |
| Set `MALLOC_ARENA_MAX=2` for the old executable | Exploratory settled RSS fell from 1289 to 844 MiB. Rapid-switch group p95s included 85, 158, 76 and 100 ms; corresponding default groups were much lower. The complete single-run samples are retained in the experiment JSON. | Not shipped. It reduced memory less than the worker change and introduced undesirable latency in this trial; it also targets glibc rather than macOS. Reevaluate only as a controlled allocator experiment on the target OS, with repeated latency distributions. |
| Walk contiguous RGBA bytes and do the original floating-point blend directly | Exploratory blend time improved from approximately 151 to 111 ms, still above the 80 ms CPU gate. The temporary code/raw output was not retained; this number is weaker evidence than the committed paired results. | Superseded by channel lookup (32–36 ms). Revisit compiler vectorization/SIMD if target hardware or image-size crossover makes the lookup slower. |
| Drop only the CPU image handles when switching images | CPU ownership looked released, but renderer atlas textures remained resident and browsing memory continued to grow. | Insufficient. Explicit atlas eviction is required for the current pinned GPUI version. Recheck the ownership contract after a GPUI upgrade. |
| Create the difference render buffer eagerly | Paid about 64 MiB for a 4K buffer even when the user stayed in two-up mode. | Replaced by lazy creation. Reconsider prewarming only if mode-switch latency matters more than startup/memory and evidence supports it. |
| Retain full syntax trees for inexpensive later range queries | Queries were convenient, but large-file/multi-pane residency was high. | Replaced by compact spans for a viewer. Incremental editing would change this trade-off; reevaluate then. |
| Collect every repository hit and truncate afterward | A nominal 10,000-hit limit still took 150 ms and allocated excess hits. | Replaced by terminating the scan at the cap. Preserve the streaming/cancellation contract in future search redesigns. |

These results do not establish that allocator tuning or a direct SIMD blend is universally bad. They explain why those approaches were not selected in this version.

## Correctness and measurement discoveries

- A conflict plus a common added EOF newline/blank line crashed merge refinement (`3ce1b3a`). The original timing fixture missed it. Small reproductions and the generated large merge now cover it.
- Keyboard merge acceptance updated state without requesting repaint (`01c7888`). Model tests passed, while a UI probe saw three-second repaint timeouts. All four accept shortcuts and undo now repaint. Keep both model and UI checks.
- The initial three-second RSS probe missed pre-paint high-water memory. The updated Linux collector samples before paint and includes kernel high-water data; macOS uses sampled peaks and labels that limitation.
- A fresh application cache is not a cold OS cache. A first launch in an ordinary session is not a cold-boot measurement.
- File navigation's first damage may show loading rather than completed content. Separate that metric from actual document readiness; do not call it total switch latency or FPS.
- Hard timing ceilings calibrated to one fast workstation are unsuitable as universal cross-machine pass criteria. The portable suite records metrics by default, with explicit optional absolute and baseline-relative gates.
- The old history benchmark used `/proc` plus a hardcoded page size and silently produced zero RSS off Linux. Its benchmark-only resident-memory query is now portable and reports unavailable readings explicitly.

## Not tried in these passes

GPU-side blending, explicit SIMD/integer blend kernels, alternative allocators, native hardware frame tracing, multi-worker scheduling tuned by workload, and a full diff-engine algorithm replacement were not evaluated. Do not list them as failed experiments. The existing `dist` profile uses thin LTO and one codegen unit, but these measurements used `release`; this pass did not establish a release-versus-dist performance difference.

Potential next experiments should begin with the remaining measured bottleneck or a new platform result: native 4K image interaction, content-ready latency behind a long in-flight diff, delayed syntax readiness, or the base renderer footprint. Keep correctness checks and memory alongside speed so an improvement in one metric does not hide a regression elsewhere.

## Shared-core extraction and terminal preview

Ratatui 0.30.2/Crossterm 0.29.0 are isolated in the terminal adapter. Existing GUI
dependency versions were deliberately held fixed; a GPUI upgrade was not tested.

| Decision / experiment | Evidence and outcome | Reevaluation trigger |
| --- | --- | --- |
| Share text loading, view commands and search through direct Rust calls; make GPUI optional | Kept. Five-pair startup medians remained within observed variation: small 99 → 99 ms, 100k text 169 → 168 ms, merge 271 → 272 ms. Standalone terminal dependency tree excludes GPUI. | Repeat the same baseline comparison after each further workflow extraction. Full GUI orchestration is not shared yet. |
| Reuse the existing document worker; poll jobs only while pending and wait on input while idle | Kept. Three terminal probes recorded zero idle bytes and zero CPU at collector resolution; final 500-input probe settled at about 50 MiB. This pass did not compare against a deliberately busy event loop. | Pathological diff readiness, concurrent sessions, slower machines. A running diff is not forcibly canceled. |
| Keep only the active decoded terminal comparison and remember explicit folds | Kept as the initial policy. Rapid-switch tests reject stale results and retain requested folds. Reopening a file reloads/recomputes it; fold state can still retain copied changed text across files. | Measure repeated-file readiness and fold-state memory before introducing a bounded cache or more compact fold identities. |
| Restrict terminal rendering to visible cells and the long-line prefix; binary-search highlight overlap | Kept. 100k-line scroll/render median about 0.18 ms; five-megabyte long-line search rendering 0.015 ms in the full suite, 0.028 ms in the final isolated run. No separate before/after implementation benchmark was retained for this choice. | Wider viewports, removal of the display cap, syntax colors, dense non-ASCII matches. |
| Copy fold text on every repaint-style command | Removed during review: scrolling-mode/navigation actions do not change fold state. Snapshot it only for fold/unfold. Correctness tests and final benchmarks passed; no isolated speedup is claimed. | Future editing/reload behavior that needs persistent block identities. |
| Treat the first flagged large-file search sample as a regression | Inconclusive initially: full-suite first-damage medians 18.44 → 27.83 ms. Controlled typing/clearing repeated 60 times per executable measured 23.92 → 23.81 ms for typing; component search was also stable. No search rewrite was justified. | Reproduce on another renderer/machine or with a query-specific case; preserve the original flagged data. |

That historical preview lacked syntax colors, image presentation, merge and write
workflows; the subsequent parity implementation adds them. The preview’s smaller
footprint cannot establish a speed ratio for equivalent complete workloads. Likewise, PTY output latency is not
physical-display latency. An IPC service, async runtime, alternate diff engine
and additional document workers were not evaluated in this pass.

## GUI/TUI workflow parity

These decisions extend the preview. Shared behavior uses direct in-process Rust
calls; frontend scheduling and renderer resources stay in their adapters. Keep
this distinction when reevaluating an extraction: sharing a model does not prove
its controls, asynchronous acceptance or presentation are correct.

| Decision / experiment | Outcome and evidence | Reevaluation trigger |
| --- | --- | --- |
| Shared comparison, editing, merge/version/conflict, repository/PR, image and search state/commands | Kept. Core byte/state tests plus real GPUI and terminal event/render tests cover adapter wiring. GUI atlas eviction, lazy Difference texture, bounded caches and polling cadence are preserved. | Any new command, changed behavior or frontend scheduling change; replay both adapters. |
| Read/prepare text or images once, share decoded documents through Arc | Kept. Tests assert session/visual ownership shares the same document; canceled results and closed views lose weak ownership. No isolated speedup is claimed. | Additional caches or a new rendering protocol that duplicates the same decoded pixels. |
| Paint only visible image pixels, syntax spans and search matches | Kept. Terminal raster work is viewport-sized rather than a full 4K blend allocation. Eleven alternating hit-lookup trials reduced gathering 100 visible lines from 0.3455 to 0.00538 ms; hit counts are equal. This measures lookup, not total frame time. | Larger viewports, different image sampling or unsorted hit storage. |
| Coalesce streamed blame into immutable 256-line Arc chunks and dirty indices | Kept. Eleven equivalent fragmented-history pairs: producer 3.53 → 3.38 ms, UI ingestion 0.0576 → 0.00393 ms, 100ms-consumer readiness 100.14 → 100.08 ms. Estimated line storage 65,536 → 41,080 bytes excludes allocator headers and commit/path storage. | Different producer/consumer cadence, huge fragmented histories or increased retained snapshots. |
| Bounded 32-message blame channel | Rejected. Backpressure made a 1,280-hunk history take about 3,904 ms under the preserved 100ms GUI poll cadence. Coalesced chunks bound retained updates without blocking the producer. | A genuinely event-driven consumer or a different producer protocol; benchmark end-to-end readiness. |
| One serial worker for both blame sides and commit details | Rejected during implementation: a slow side blocked the other. Separate reusable side/detail workers preserve concurrency and bounded thread reuse. No isolated paired timing was saved for this rejected trial. | Scheduler changes; compare both-side readiness and residency, not only thread count. |
| Compact inverse edits, retained Applied/Undone records and shared refresh remapping | Kept. Fully applied files omitted from a new Git diff remain navigable with Undo; insertion/reordering remaps history by group/path identity, with snapshot/fingerprint write guards. Core and real terminal refresh/write tests verify the correct path. | Renames across refresh, overlapping edits, stale disk writes and large repeated undo histories. |
| Compact fold IDs and bounded eight-file placement cache | Kept. Removed unused GUI document fingerprinting on file leave, which would scan entire documents for state the GUI does not consume. Ordinary empty history/remap paths allocate nothing. No isolated speedup claimed. | File eviction/reload and content changing under a saved fold identity. |
| Independent terminal views retain their own comparison | Kept. Four 4K views intentionally scale approximately linearly; closing views releases Arc ownership. RSS may retain allocator pages. This is a workflow requirement, not a bounded whole-process memory promise. | More simultaneous views, slower machines, or a shared bounded image/document cache. |
| Treat first full-suite component flags as established regressions | Inconclusive. An early eleven-pair run found view construction 1.73 → 1.69 ms; a later pre-review run pooled 1.25 → 1.52 ms with broad process-to-process variation, while its full suite measured 0.838 → 0.860 ms. Construction code is unchanged. Later alternating ASCII decoding measured 13.47 → 13.48 ms, failing to reproduce its large full-suite flag. Preserve favorable and unfavorable distributions; use the final product measurements and report alongside them. | Repeatable comparable samples on another machine; never silently discard unfavorable samples. |

Adapter checks found real defects that model tests alone missed: a terminal
popup painted before the repository was obscured; a view banner overlapped the
mouse-active repository header; F8 activation skipped stale-disk/head checks;
empty GUI refresh rendering indexed a nonexistent comparison; and terminal F3
prioritized Change Set search over ordinary Find. Reopening Find now recomputes
for the focused side and caret. Option recomparison preserves the active document, find/selection and
visual resources, including image mode/zoom. Merge previews expose the nested
comparison menu, completed Git operations return to history, and GUI staging
refuses unsaved binary choices. Refresh also needed shared selection/filter
plans, pinned initial commit specs and rejection of stale followed-history
results. Keep these regressions alongside benchmarks. A real probe also crossed local
midnight and exposed a collector assertion using Git’s committer/local date
against the app’s author/UTC blame date. The collector now uses the author
timestamp in UTC, with a timezone-boundary test; failed cases stop the suite
immediately while preserving their report.

A repeated GUI merge probe exposed a second collector defect: launching from
the checkout with Result equal to Base resumed an already resolved result. Its
"accept" action showed "No change here" instead. The approximately 1,614ms damage
sample was the 1,600ms toast expiry plus a frame; toast creation lacked an
immediate notify. A real GPUI key/notification test failed before the fix and
passed afterward. Corrected probes run disposable copies outside Git and verify
saved bytes for every choice and exact Undo. Historical GUI merge acceptance
samples from workload version 1 do not establish acceptance performance.

The final review also added a shared whole-version disk guard (binary, deletion
and symlink choices), which had been missing from the original GUI picker.
Loaders capture a streaming fingerprint with a 64KiB buffer off the UI thread;
activation checks metadata/link targets, writes verify content, and successful
writes reuse the chosen bytes for the new fingerprint. Repeated Save/Done
explicitly confirms overwrite; Reload discards choices and retains external
bytes. No full binary copy is kept just for validation. Adapter regressions
cover refusal, confirmation and reload, including a larger-than-buffer file.
Additional review fixes retain explicit commit selection against delayed stream
batches, reject stale follow results after Show in Graph, guard narrow commit
popups and display image path headers. These are correctness fixes; no isolated
performance improvement is claimed for them.

The complete rendering check then caught `--name` suppressing SVG detection.
Prepared comparisons now prefer the actual SVG filename for image detection,
while preserving the display-name extension fallback used by difftool temporary
files. The helper borrows paths; it neither rereads nor copies the input. Core
pixel assertions and terminal headers/file-switch/name regression checks cover
both detection and visible presentation.

The comprehensive suite adds producer/consumer blame, streamed search,
terminal lifecycle/merge/independent-view stress and current-cell PTY workflow
assertions. Native macOS, physical display timing and authenticated GitHub timing
remain unverified. CPU cell rendering and PTY byte feedback do not measure the
terminal emulator’s display latency.

The final Linux parity run passed 116 cases/364 metrics. Focused decode and image switches did not reproduce the
initial flags. GUI settled startup RSS stayed close to the saved preview. The
corrected merge paint median rose 12ms in one five-pair set, with overlapping
ranges and equivalent 114ms load-to-paint medians; this remains inconclusive.
Terminal first content improved 115 → 37ms and settled RSS 50 → 48 MiB, while
empty paint rose 0.43ms and peak RSS about 4.62 MiB. Preserve those distinctions
when reevaluating the 16ms busy poll and early document publication. A one-ms Unicode load flag had no dedicated paired rerun.

## GUI-like terminal chrome and crash follow-up (2026-10-04)

The GUI crash was obsolete Change Set search indices surviving a repository
selection change. A real GPUI test reproduced index 6 against a four-file list;
selection replacement now cancels search and clears its menus, including empty
selections. This is a correctness fix; no algorithm speedup is claimed.

Terminal toolbars use borrowed fixed labels and disabled reasons. Ordinary
positive-width text avoids duplicate grapheme processing in cell drawing;
controls and zero-width/combined sequences retain the explicit safe path.
The toolbar caches at most three cell rows, invalidating on labels, availability,
active/focused controls and geometry. It clears the cache on zero-size frames.
The File Navigator caches grouped rows on Change Set identity and holds a Weak
reference; rendering visits visible rows, with selection lookup only when it
changes. Its 10,000-entry benchmark exercises navigator metadata/rendering,
not 10,000 Git reads or document loads.

An initial toolbar build measured 0.187 → 0.202ms for 100k scroll/render in eleven
alternating pairs. Borrowed labels/text drawing reduced the gap (0.183 → 0.189ms
in another set). Bounded cell caching measured 0.187 → 0.172ms. These are separate
sets with overlapping ranges; use the final paired distributions for acceptance.
Repeated zero-size frames caught a stale cached-rectangle panic before release;
a regression fails without cache invalidation and passes with it.

The existing 16ms busy poll can delay a small job completing just after a fast
paint. A 100ms startup/input window now polls pending work at 1ms, then returns
to 16ms; settled terminals still block on input and do not periodically redraw.
Commit details and first-content probes check the outcome and idle CPU/output.
No worker/thread or document copy was added for this change.

The first commit-inspection comparison was misleading: background log text
could satisfy the old readiness check while the modal was still loading.
Workload version 3 requires its author/email line. Keep version-2 samples as
diagnostics and exclude that metric from performance conclusions. This
correction is covered by a collector regression; comparisons across workload
versions remain rejected. An earlier full comparison also rejected an omitted
renderer label; the actual cases passed, but that run is not labeled an accepted
comparison. No new allocator or diff-algorithm experiment
was attempted in this presentation pass.

The final presentation/crash run passed 120 cases, 368 metrics. First content
improved 37.73 → 20.07ms; loaded commit details 17.52 → 4.31ms using corrected
readiness. Input stayed near 0.42ms, and settled idle produced zero output and CPU
ticks at OS accounting resolution. The PTY RSS medians cross two observed bands
near 46 and 49 MiB; retain the overlapping ranges rather than asserting identical
memory from one median. Final viewport render measured 0.199 → 0.174ms in five
pairs, with overlapping ranges. Some tiny presentation paths cost a few more
microseconds; distinguish them from complete workflow feedback.

A compiler-inlining hint on the shared syntax color lookup was tried and rejected:
its five-pair 50-row syntax median remained 5.32µs (saved baseline 2.73µs), versus
5.28µs before the hint. The hint was reverted. Shared styling still costs about
2.8µs more in that isolated probe, with no corresponding full viewport slowdown
in the paired set. If profiling identifies token styling as a material cost on
another machine or viewport size, reevaluate it using both complete frames and
correct palette/diff-background assertions. Do not add caches solely to erase a
microbenchmark difference without showing an interaction benefit.

## Record a new experiment

For every trial, record:

1. Hypothesis and affected workload; baseline/candidate revision or patch.
2. Exact command, build/toolchain, hardware/OS, renderer, cache state, and fixture identity.
3. Raw distributions and memory timeline, correctness checks, and unrelated-path regressions.
4. Outcome: kept, rejected, superseded, inconclusive, or not run. State trade-offs and evidence quality.
5. Conditions that would justify reevaluation, plus a saved result/report link.

Keep exploratory notes separate from repeatable paired results. If the candidate code or raw trace was not retained, say so rather than presenting an approximate remembered result as a benchmark guarantee.

## About logo and Linux identity — 2026-10-04

About information and availability are shared compile-time data. Both adapters
expose the command while a comparison loads. There are no Git/version subprocesses,
network requests, new dependencies, build scripts or generated work at startup.
Linux packages install the original 1024×1024 macOS PNG and desktop entry; GPUI
sets `app_id = lenz` to match that entry, without loading a window icon at startup.
Desktop-launch repository selection remains outside this change.

The GUI embeds an 11.2 KiB 96×96 PNG, decodes it only on opening About, and drops
its RenderImage ownership and renderer atlas entry on dismissal. The TUI embeds 2,304 raw RGBA bytes and
renders 24×12 half-block cells, compositing transparency against the current
palette. Export is a development-only Pillow script, never part of Cargo or
runtime execution. The original icon and export provenance are retained.

The full-size raster in the TUI and eager GUI decoding were considered and not
implemented; they were not benchmarked experiments. They would add work/resources
without improving the small presentation. Future investigation could compare a
raw GUI raster against lazy PNG decoding if About opening becomes a bottleneck.
Do not treat this as a measured improvement from an eager/full-size prototype.

Validation and measured memory/timing results are recorded in the
About follow-up, including renderer/allocator
capacity retained after dismissal and any unfavorable comparison samples.

The first About build showed a paired TUI feedback regression (0.419 → 0.541 ms).
CPU sampling found refinement candidate polling repeatedly computing `side_top`
inside the block filter; it accounted for roughly half the sampled user cycles.
The viewport is immutable during that scan. Hoisting its two top positions out
of the loop removes repeated segment binary searches, with only two stack floats
and no cache to invalidate. This changes polling from O(blocks × log segments)
to O(blocks + log segments), preserving candidate filtering in Shared, Independent
and Padded modes. An eleven-pair probe with the optimization measured 0.449 →
0.341 ms feedback; the final executable measured 0.415 → 0.323 ms.
The suite now benchmarks polling with 5,000 mostly offscreen blocks in all modes.

No compiler inlining hint was added. A speculative About-code-placement
explanation was not established: the popup function was actually smaller after
the change, and CPU samples identified the existing shared polling work. The
initial burst-input profiler attempt did not drain all queued keys before quit;
its incomplete run is diagnostic only. The valid profile sends one acknowledged
input at a time. A copied historical workflow driver initially lacked its helper
import path; it was resumed with the helper path set. The missing-import attempt is retained as a diagnostic, not an application correctness failure. The incomplete burst trace was replaced by the acknowledged-input profile; this notebook records that rejected attempt.


Review also caught unbounded GUI End scrolling, unreadable narrow rows, nested
terminal modal input reaching version/save controls, and an empty launcher
retaining a synthetic document. Regression tests reproduced and fixed these;
empty viewers now reject invalid loads and display an empty state. GUI dismissal
explicitly removes the logo from the sprite atlas, matching existing image-view
cleanup. The Linux entry launches standalone About (`--about`) so it opens from
outside Git; a repository chooser remains unimplemented.

The first full collection with the standalone startup case failed after component
workloads because the collector did not import `tempfile`. That partial run is
retained; the import was corrected and a complete new run collected. It is not
counted as an application failure or accepted full-suite result.

Final eleven-pair feedback was 0.415 → 0.323 ms (330 inputs per build; exact final
TUI executable). Five startup pairs stayed close, and flagged cancellation,
view-close, merge and image timing ratios did not reproduce in fresh pairs.
Settled TUI medians were 46.40 → 48.80 MiB within overlapping 46–49 MiB bands;
the cause of those bands was not established. GUI popup reopening retained about
4 MiB of allocator/renderer capacity after dismissal. Neither Arc release nor a loose growth ceiling
proves all residency returns to its original value.


### macOS Dock icon — 2026-10-11

A bare `lenz` executable shows the generic "exec" tile in the Dock. Release packages now put
the GUI in an ad-hoc signed `Lenz.app` (`packaging/package.sh`, the Homebrew formula links
`bin/lenz` into it). macOS associates the process with the bundle even when it is started
through that symlink, from a terminal or as a git difftool, so the logo shows from launch to
quit (`NSRunningApplication` reports `bundleURL` = `Lenz.app` and the logo as its icon). Outside
a bundle (development builds) the GUI sets `NSApplication.applicationIconImage` from an
embedded 256×256 export (57 KiB) after each window's first frame has been presented (two
chained next-frame callbacks), so first paint does no image work; the generic tile still
shows before that and while the process quits, which is what the bundle fixes. Inside a
bundle the runtime path returns after one path check (0.1 ms). `NSRunningApplication.icon`
reports the file or bundle icon, not the runtime one; `LENZ_TIMINGS` prints
`lenz: dock icon set|not set in N ms`.

| Experiment | Outcome |
|---|---|
| 512×512 export | **Rejected.** Install 28.9–30.6 ms on the main thread after first paint (five launches); AppKit decodes at set time. |
| Runtime icon only, no bundle | **Insufficient.** The generic tile showed while launching and quitting (reported by the user); only an icon attached to the executable covers those. |
| Finder custom icon on the bare executable (`NSWorkspace.setIcon`) | **Works but rejected.** Reported correctly, but it lives in extended attributes that copies, tarballs and Homebrew can drop. |
| `Lenz.app` bundle with the existing `assets/lenz.icns`, launched through a `bin`-style symlink | **Kept.** Bundle recognised and the logo reported from the real `package.sh` tarball; the linker's ad-hoc signature does not cover a bundle (`codesign -v` failed), so the package signs the bundle (valid under `--strict`). First paint from the bundle 241–297 ms in two launches, in line with the bare build. |
| 256×256 export, the largest a Dock or app-switcher tile draws on Retina (the development-build path) | **Kept, pending approval of its cost.** Install 9.8–10.1 ms (five launches). Paired native startup, six alternating pairs: first paint small 233 → 228.5 ms, generated 100k 295.5 → 302.5; a ten-pair recheck of generated gave medians 311 → 316.5 with overlapping ranges (293–351 vs 297–328 plus one 498 outlier), consistent with no change since the work follows the first frame. Footprint +2.2 MiB on small (88.3 → 90.5) and +2.6 on generated (139.0 → 141.6), consistently: AppKit's retained icon. Input during the 10 ms after first paint waits for it; the macOS interaction latency suite does not exist, so that is unmeasured. Raw samples in `target/perf/dock-icon/`. |

The terminal frontend has no Dock presence; this is GUI platform presentation only.

## Crash diagnostics — 2026-10-04

Shared std-only diagnostics installs before adapter setup;
healthy startup performs no log lookup or filesystem/subprocess/network work.
A bounded 32-label ring tracks semantic operations without copying documents or
query strings. Backtrace formatting and private atomic writes occur on errors;
latest-report lookup runs only when requested, off the input/render thread.
Function symbols remain in distribution builds so abort-profile reports are useful.

| Approach or experiment | Outcome and evidence | Reconsider when |
| --- | --- | --- |
| Shared panic/error reports and explicit issue drafts | Kept. Both CLIs, real adapter menus, abort probes and terminal cleanup pass. GUI startup and 100k-line input pairs remain close to the saved baseline. | Any new adapter or worker failure bypasses the shared reporter. |
| Log lookup at startup; raw logs in issue URLs | Considered and not implemented or benchmarked. They add startup I/O or send private data before review. | A separately authorized reporting workflow needs different behavior. |
| Initial one-run performance comparison | Superseded by the post-review candidate and alternating probes. Retained adverse/inconclusive samples, including a slower history filter. | A timing flag reproduces in a controlled workload. |
| Focused history-filter and terminal startup replay | The filter gap reversed in 84 samples per build; the earlier paint gap shrank in 31 startup pairs. No speculative optimization was made. | Longer same-boundary runs show a consistent gap. |
| Decode, blame publication and queued view component ratios | Inconclusive. Repeated pooled medians remained higher with overlapping ranges; the reporter is not installed in those test processes. Retained all distributions and made no compiler/inlining change to chase them. | Actual application profiles identify an affected path and repeatable cost. |

The full-profile run covered the 49-case component/PTY subset with ten-second
mixed stress; GUI startup/interaction suite cases were skipped because Xvfb was
not on PATH. Supplemental probes used its discovered executable on owned private
displays. Native macOS and the complete GUI stress matrix remain unverified.
The initial component driver parsed stdout while metrics were on stderr;
measurements were recovered from the retained combined logs, and the saved
reproduction driver now reads both streams. This was a collection issue, not an
application failure. Earlier terminal smoke/reload driver failures and their
corrected reruns are retained in the evidence.


## Shared themes — 2026-10-04

Verification covered shared palettes/selection, custom files, atomic settings and
live Omarchy updates. Both adapters borrow immutable snapshots; parsing, discovery, writes and watches
belong to a bounded shared service. Documents, syntax, undo, images and lazy
About resources retain ownership through theme changes.

| Approach or experiment | Outcome and evidence | Reconsider when |
| --- | --- | --- |
| Immutable palettes with semantic overrides and shared selection | Kept. Six presets, strict user TOML, core command/persistence checks and real adapter input pass. | New semantic roles or a versioned format are needed. |
| Filesystem notifications plus parent/identity tracking | Kept. Directory and symlink swaps followed by target edits pass; failures explicitly use 1-second polling. | Additional filesystems or platform backends are supported. |
| Accepting read-access events | Rejected after actual stress exposed feedback reads: .24 CPU seconds in a .5-second settled interval. Filtering Access events restores zero sampled idle CPU. | A backend needs an explicitly different event classification. |
| Path-only watch registration | Replaced with device/inode comparisons. Without it, an atomic directory replacement detached the subsequent file-edit watch. | A non-Linux watcher needs another identity scheme. |
| Eager terminal event/thread startup | Replaced with initial palette resolution followed by worker/input activation after first paint; activation rescans. Five paired first paints are 2.038 → 2.169 ms. | Startup traces identify additional deferred work. |
| Terminal EventStream and theme-channel wait | Accepted as a known cost (2026-10-05). It wakes an idle terminal without redraw polling, but adds a reader-thread hop. Earlier focus samples .313 → .562 / .486 → .583 ms; latest .481 → .365 ms and resize .325 → .433 ms. The net effect varies; all samples remain retained. | A simpler single-thread multiplexing API can preserve supported input/resize/quit behavior. |
| Elapsed notification settling and deep ancestor discovery | Kept after final review reproduced premature fallback during notification bursts and no watches below deep missing roots. Last colors survive staged replacement; watch-count bounds apply to existing ancestors. Final live receipt median ~51 ms preserves the intended debounce. | Replacement contracts or notification backends change. |
| Release image-harness timing flag | Retained as a limitation: CPU-pinned 15-pair blend 33.384 → 41.204 ms. Production blend has identical normalized instructions and five real 4K GUI input pairs do not reproduce a slowdown. Unrelated image code is unchanged. | A production image workload reproduces the slowdown or compiler profiling isolates a correct fix. |
| Per-token environment reads in test helpers | Removed. Legacy tests cache once; production uses explicit snapshots. Paired 50-row syntax .0033 → .0027 ms. | Tests need a genuinely dynamic environment fixture. |
| Full-profile timing flags alone | Inconclusive. An unchanged engine executable's split timing moved ~30%; alternating repeats clear decoding/image/tab flags. GUI scroll-mode ratios reverse on repeat. Preserve all distributions. | Repeated same-boundary samples and actual profiles identify a reproducible cost. |

The 60-second GUI, production-PTY and TestBackend theme runs show memory plateaus
within their measured durations. GUI RSS retains initial resize allocations;
this is not GPU allocation measurement or leak proof. The full GUI matrix,
15-minute mixed stress and native macOS remain unverified. Collector target
selection and transient fixture-lock handling were fixed with Python regressions;
existing workload-version-3 metric endpoints remain unchanged.


## Pane input and contextual actions — 2026-10-05

Verification covered both adapters and guarded indexed-version discard. Shared commands and
write/undo safety stay in the core; hit-testing and presentation stay in adapters.

| Approach or experiment | Outcome and evidence | Reconsider when |
| --- | --- | --- |
| Preserve exact displayed positions and folding through equivalent recomputation | Kept. Raw anchors lose positions on collapsed rows; actual GUI option changes and core independent-scroll/folded-tail regressions retain the frame. | Layout geometry changes or a different scroll mode requires new placement. |
| Selecting the already-active option | Kept as a repaint without starting another diff. Actual GUI generation/frame assertions pass. | An explicit force-refresh command is introduced. |
| Rebuild display rows on every option change | Removed. Rebuild only when retained presentation differs. Earlier resident-memory differences did not reproduce consistently; no claimed memory gain. | A presentation transition requires rebuilding. |
| Copy all block ranges to verify compatible geometry | Replaced with a block-count/range fingerprint, computed during existing preparation. Retains no row/text copies. Last paired interaction RSS 297.5 → 297.1 MiB; allocator causality remains inconclusive. | A demonstrated fingerprint collision or changed geometry contract needs stronger equality. |
| Construct whole-change clipboard strings to paint disabled menu items | Removed. Shared metadata/range validation runs first; materialization happens only on activation. 100k-line dark/light menu cycles reach stable RSS for 20 seconds. | A new copy action needs another range rule. |
| Scroll beyond the final displayed row | Fixed in the shared view clamp. Initial blank-region flicker probes were invalid and are retained separately; End then Up and empty-state checks pass. | Layout/scroll semantics change. |
| Terminal feedback ratios from one trial | Inconclusive. Repeated alternating pairs reverse small differences; final first paint 2.296 → 2.195 ms and focus feedback .595 → .576 ms. No promised speedup. | Repeated actual workloads reproduce a regression with profiles. |
| Context menus through the Version Picker's parent list | Fixed modal precedence and preview layout. A real two-file modify/delete conflict checks list navigation, preview menu dismissal and unchanged file bytes. | New embedded workflows introduce another parent/child input boundary. |

The final production flicker run and PTY workflow checks use rebuilt executables.
Earlier startup/context and interaction collections precede the final cold menu
guard and terminal Version Picker cleanup; their binary identities and scope are
explicit in the evidence. Native macOS, the full startup matrix, fifteen-minute
stress and the baseline-failing broad PTY resize workload remain unverified.


## Horizontal text scrolling — 2026-10-05

Release verification covered separate comparison/merge offsets, horizontal wheel and Shift-wheel, and
Ctrl-Alt keyboard/menu commands. Geometry and width caches stay in the adapters.

| Approach | Outcome |
| --- | --- |
| One shared horizontal offset | Replaced. Native right-pane input changed 67 samples of the left source rectangle; separate offsets preserve every sampled left frame. Revisited 2026-10-22 at the maintainer's request: the comparison Sides share their position again in every Scroll Mode but Independent (`ScrollMode::shares_horizontal`), kept as two adapter offsets written together, so the left rectangle now moves with right-pane input by design; Merge panes stay separate. Not re-measured. |
| Width scans on every input/render | Avoided. Lazy per-source widths use an ASCII fast path, capped Unicode/tab projection and invalidation on document/result changes; ordinary first paint does no width scan. |
| Pixel/cell offsets reused for hit-testing and caret reveal | Kept. Real input tests preserve the other pane's selection and exact bytes through menus/questions, resize and reload. |
| Merge width invalidation coupled to visible file list | Fixed. A real two-file conflict test at 60 columns reproduced stale offsets after switching to a short file. Invalidation now also runs while the list is hidden; final production PTY stress and conflict workflows pass. |
| Ctrl-Alt arrows for horizontal movement | Kept. GUI Alt arrows already switch files; plain arrows retain caret/navigation behavior. Shared comparison menu labels/availability provide alternate controls. |
| Small GUI startup delta treated as noise after one pair | Rejected. Reversed order and residency components were collected. Pooled medians are 189→195ms and 240.6→242.1MiB; mostly file-backed pages, with overlapping anonymous samples. No claimed preservation or gain; the maintainer accepted the measured startup cost. |

Twenty-second native/PTY scroll workloads reach stable measured residency;
terminal idle output/CPU and restoration assertions pass. Native macOS, physical
display timing and fifteen-minute stress remain unverified.


## PR descriptions and comments — 2026-10-05

Verification covered shared paginated loading and both adapters' complete read-only details dialogs.

| Approach or experiment | Outcome and evidence | Reconsider when |
| --- | --- | --- |
| Shared request identity, pagination and cached section text | Kept. Replaced requests and partial/stalled replies are rejected; full bodies, refreshed text and deleted authors pass core and adapter checks. | A new remote operation needs different consistency rules. |
| Eager GUI dialog cache and inactive render reset | Removed after initial measurements. Dialog ownership is optional and drops on close. Final six-pair standalone paint is 125.5→126.5 ms, RSS 215.2→215.1 MiB; no claimed speedup. | Allocation profiles identify another cold-path cost. |
| Per-grapheme wrapping for ordinary ASCII | Replaced with byte chunking for ASCII, preserving grapheme-safe Unicode. Earlier timing overlaps compilation; no causal latency gain claimed. | Text layout requirements change. |
| Materialize all rendered rows on each event | Avoided. Shared text is cached by section/result, wrapped rows by content identity/width, painting by viewport. Same-section commands preserve identity. | Rich Markdown requires a bounded layout model. |
| Terminal full-details popup cost | Accepted as a known cost (2026-10-05). Final paired opening 1.550→1.906 ms; PR RSS 9.914→10.117 MiB. Repeated opening and 20.066-second stress reach constant sampled RSS. | User requests optimization or a larger fixture exposes a responsiveness issue. |

Darcula/Light native GUI and all six terminal palettes are covered; tiny/Unicode
and modal input checks pass. Real GitHub latency, native macOS, GPU allocations
and fifteen-minute stress remain unverified.


## Rendered Markdown — 2026-10-05

Release verification covered bounded shared preparation and both adapters' real controls, completed-tail
navigation, copy, file changes and independent-view lifetime.

| Approach or experiment | Outcome and evidence | Reconsider when |
| --- | --- | --- |
| Source-only eager Markdown work | Avoided. Cold tests assert no parsed pair or adapter layout; Source retains at most the active semantic pair after opting in and drops adapter layout/syntax ownership. | New cold allocations appear in profiles. |
| Repeated GPUI glyph scans for each wrapped visual row | Repaired after nine-event paragraphs exposed 16–19-second 1 MiB toggles. Temporary run metadata and borrowed native glyphs reduce this to 490 ms cold / 33–46 ms warm, preserving native lookup semantics and existing row shaping. | Native glyph ordering or wrapping semantics change. |
| Allocate per-glyph lookup vectors for every line | Avoided for monotone native runs. Prefix maxima are needed only for reordered glyphs; synthetic/native Unicode equivalence and 100k-glyph allocation-structure assertions cover this boundary. | Profiles show a significant reordered-run workload. |
| Default TestAppContext as proof of native shaping | Rejected. It used NoopTextSystem. Those timings remain explicitly invalid; corrected release measurements use the actual platform text system. | GPUI testing APIs change. |
| First XDamage as completed rendering | Rejected. Production feedback and native shaped-frame completion are separate metrics with different boundaries. | Production exposes a justified completion boundary without benchmark instrumentation. |
| Fallback status or stale Source tail as terminal readiness | Rejected through collector regressions. Current screen plus completed Rendered status plus real tail navigation are required; Preparing and fallback cannot pass. | Terminal status/pane layout changes. |
| Sandbox SIGWINCH failure as a product resize limitation | Rejected. Both builds produce resize output outside sandbox with verified controlling terminals; full native resize assertions pass. Combined resize+End remains separately labeled. | A supported native run reproduces failure. |
| Source timing differences from isolated pairs | Inconclusive. Repeated/reversed GUI and TUI samples vary in direction; no speedup or loose-ceiling preservation claim. | Repeated comparable profiles establish a concrete cause. |
| TUI RSS mixture median as preservation | Rejected. Per-band smaps exposes +1.61–1.64 MiB, mostly executable pages, with unchanged heap bands. This historical checkpoint preceded the final repair; the final baseline-relative costs were accepted on 2026-10-05. | An evidence-supported narrow optimization appears. |
| Fixed menu input while copy/Find state remains active | Collector corrected. Copy selection changes End semantics, and repository Escape opens History; retained failures and screenshots explain the corrected standalone Find/stress sequences. | Input/modal routing changes. |

The full pre-repair supported matrix passed 132 cases/389 metrics. Final repaired
workspace/core/actual GUI/all-theme TUI/Clippy/Python checks and affected release
GUI workloads were rerun; the TUI production binary is byte-identical. Native
macOS, physical display/GPU memory, fifteen-minute stress and external PR latency
remain unverified. Bounded RSS plateaus are not proof of leak freedom.

## 2026-10-05 final rendered Markdown navigation/context repairs

The final review's point-boundary, markup-marker, Source viewport, TUI reflow and
GUI context-pointer failures are repaired at runtime commit `40bcc45`.

- Shared source-point mapping with forward affinity fixes distant changes in a
  single paragraph; range-overlap queries remain for ranges. Reapplying semantic
  anchors after native layout replacement fixes reflow, and current Source top
  seeds mode switches without mutating hunk/selection state. Native GUI regression
  geometry must be explicitly smaller than the long paragraph: default window
  geometry initially allowed the distant change to remain visible and was not a
  useful red oracle. Actual platform fonts plus an 800×480 window reproduce it.
- Skipping linked-image empty leaves requires keeping their outer link source
  wrapper and metadata. Expanding all image ranges to entire paragraphs was
  rejected by the existing non-monotone inline-image test; restricting the wrapper
  to an enclosing link preserves source accounting and complete linked-image copy.
- Three paired/reversed medium workloads pass. A two-sample TUI n/p timing signal
  did not reproduce in four alternating 60-event pairs (240 events per build,
  pooled median 0.832→0.581 ms); do not infer a general speedup. GUI/TUI reflow and
  active Find samples overlap. No full unchanged 132-case suite was repeated.
- GUI/TUI production stress ran 60.57/60.54 seconds and 17/54 cycles. Last GUI
  closure samples still vary and TUI ends at 52.45 MiB; these bounded observations
  are not fifteen-minute evidence or proof of leak freedom.
- Source GUI first paint was 127→126 ms in six pairs, but RSS grew 215.6→218.2 MiB.
  Three-way smaps isolates the 2.734375 MiB baseline-relative cost to file/executable
  pages (previous repair → final is 2.4375 MiB);
  heap/anonymous ownership stays stable and cold Source tests still create no
  Markdown projection/layout/syntax. ELF `.text` grows only 2 KiB, which does not
  explain the residency amount. No speculative linker experiment was justified.
- Final TUI Source smaps cost is 1.74–1.76 MiB in the two allocator bands, mainly
  file residency. Preserve the prior binary's 1.61–1.64 MiB result separately;
  mixed-band medians remain misleading. **Both final baseline-relative
  costs were accepted on 2026-10-05: GUI ~2.6 MiB startup / 2.734375 MiB smaps and TUI 1.74–1.76 MiB.**
- GUI readiness now requires formatted prose plus the tail (oracle version 2).
  A real Source-tail negative screenshot is rejected. Initial negative-probe End
  requests landed on a blank EOF row; Up exposes the tail. Retain failed fixture
  setup separately from actual oracle verification. XDamage remains first feedback.

Final checks: 720 workspace, 453 core, 82 GUI, 144 TUI tests per six themes,
feature-specific offline PR, Clippy and 30 Python tests pass. Native macOS,
physical display/GPU memory, external PR timing and fifteen-minute stress remain
unverified. Cross-pane context selection retains its existing clicked-pane
anchor behavior; that interaction was not redesigned in this repair.


## 2026-10-06 security, reliability and compiler audit

Final runtime checks: 805 Rust tests, 23 explicitly ignored, 35 Python
tests and warning-free Clippy. GUI/TUI production builds remain separate.

| Experiment | Outcome / decision |
| --- | --- |
| Retain annotations for every visited file | Repaired. Completed annotations now follow the existing document cache; hidden pending jobs lose ownership. Direct tests prove cached-request reuse, eviction and same-key cancellation. Native twelve-file navigation peak RSS was 501.18→460.48 MiB. |
| Active-side-only annotations | Superseded before final validation because retaining completed annotations for already-cached text documents preserves warm reuse without another cache. No runtime regression is attributed to the discarded design: the exploratory collector's OCR/view boundaries differed. |
| Same-source option flicker | Two paired 60-second runs, including reversed order, recorded zero sampled source-crop mismatches. First-damage timing remains separate from physical presentation and completion. |
| 4K image memory rise in the short suite | Longer paired cycles reached ~1.21 GiB peak and ~983 MiB settled in both builds. Last-half cycle-end and final-idle slopes were zero. No ongoing growth was reproduced within 60-second runs. |
| Merge CPU at three seconds | Fifteen-second idle sampling shows startup work settling to a last-five median of 0% with occasional ~1% buckets. No persistent busy-loop repair was justified. |
| Shipping dist versus release | Existing portable ThinLTO/one-CGU dist wins 58/60 engine trial/workload medians; equal-weight geometric time ratio 0.852. Final production GUI first paint improves 88→84 ms small, 153→144 ms generated100k, 211→206 ms 4K. These are workload-specific results. |
| Opt-level 2 / target-cpu=native | Did not consistently beat ordinary dist: geometric engine time ratios 1.028 / 1.046. No flags added. Native CPU code is unsuitable as a general portable default. |
| Infer compilation cost from cached release versus fresh dist | Rejected. Build cache history differs; recorded build durations are not a clean-build comparison. |
| Eager different100k Char benchmark takes 7.43 s | Not the GUI/TUI path: product adapters use bounded visible refinement with a 100k-token guard. No speculative engine rewrite. |
| Initial changed-line-only search timing signal | Three additional alternating pairs reverse the initial difference; pooled six-launch medians are166.80→166.91 ms. No reproducible slowdown established; raw samples retained. |
| Source stress ending RSS rises 13.03 MiB in one pair | Did not repeat after restoring identical options in reverse order: final candidate319.14 MiB versus baseline318.92 MiB. Keep the initial observation; do not call either sample leak proof. |
| Startup residency | Three smaps pairs show ~1.4 MiB GUI and ~1 MiB TUI cost, primarily mapped executable pages; matched anonymous memory is stable/slightly lower. Accepted as a known cost (2026-10-06). |
| OCR failures | Excluded: whole-window OCR missed visible Difference; changed-line ECHO read ECHD. Dedicated chrome/source crops and exact per-side context checks fix the collectors. Failed runs are not application failures. |

The full132-case/389-metric suite precedes only final GUI menu/cache refinements;
shared core, engine, image decoding and the final TUI executable are unchanged.
Final GUI tests and affected navigation/repaint/startup workflows were rerun.
No changes were made to the pre-existing onion-skin lookup table. PGO, fat LTO,
alternative allocators, native macOS, physical frame presentation and GPU memory
remain unverified; absolute security and crash freedom are not established.

## 2026-10-06 repeated user-flow and parity follow-up

Final
checks passed 832 workspace Rust tests three times, 124 actual GUI checks,
485 core checks without GUI, 180 TUI checks, 43 Python checks, 23 explicitly
ignored release tests and Clippy. Production GUI/TUI builds remain separate.

| Experiment | Outcome / decision |
| --- | --- |
| Repeat shared scenarios through real adapter input | Four seeded histories × eight fixtures × 64 steps per adapter, fixed replay and pending-work races passed. Literal text/file/history expectations remain independent of the diff engine. This is bounded exploration. |
| Make clipped Help and recovery reasons reachable | GUI Help wraps/scrolls and owns modal input; TUI F2 Details exposes full notices and selected disabled reasons. Six appearances and narrow/tiny layouts passed; no new dependency. |
| Run the full native matrix | Initial run exposed GUI Find consuming PageDown after the Save guard. Explicit plain-navigation forwarding repairs it while modified document actions remain blocked. Fresh final matrix passed all 132 cases / 389 metrics; all 60 generated-100k Find-scroll inputs produced feedback. The failed run remains in the evidence. |
| Repository readiness from whole terminal text | Rejected after independent review: prior left-pane/sidebar content could falsely satisfy readiness. Distinct fixtures and current right-pane/title checks pass both adapters three times; a negative test rejects the old oracle. Native workload version is now 3. |
| Timeout only the parent process | Rejected after an actual detached child survived. Existing process helper now supports cooperative interruption and bounded cleanup of owned descendants with PID birth checks. Real-child tests prove parent cleanup and child release. Linux cleanup is verified; native macOS is unverified. |
| Paired Find/Help lifecycle, before final GUI navigation repair | 60 seconds per build: GUI 469 cycles, Find/Help medians 11.64/12.80→11.52/12.24 ms; late RSS 211.46 versus 210.36–210.94 MiB. TUI 365 cycles, medians 41.29/41.07→41.31/41.07 ms including 40 ms helper quiet time; late RSS 11.74→11.72 MiB. Bounded first feedback and residency are not physical presentation or leak proof. |
| Initial GUI startup +2 ms signal | Final three alternating pairs overlap: baseline 90–95 ms, current 91–95 ms; medians 92→93 ms and RSS 186.5→186.4 MiB. No reproducible regression established. Keep the earlier 93→95 ms samples separately. TUI header was 1.64→1.35 ms, RSS 11.64→11.68 MiB. |
| Fifteen-minute shared model/worker stress | Passed 3,980 asserted cycles over 900.2 seconds, 400 RSS samples, 315.08 MiB observed peak and zero last-quarter versus preceding-quarter growth. Seventy-two source hashes confirm unchanged shared/workload code after the final GUI navigation repair. This workload excludes rendering and disk writes. |

The final full matrix used three trials and a ten-second shared stress case;
the separately retained 900-second run supplies sustained shared-core evidence.
Final production comparison/repository/merge/versions/Markdown/images controls
passed three rounds in both adapters. Markdown readiness still requires formatted
prose and completed tail after accepting the new F2 status prefix; metric
boundaries are unchanged. Physical-display timing, GPU memory, screen-reader
behavior, live GitHub failures and native macOS remain unverified.

## 2026-10-06 GUI/TUI performance snapshot

No runtime change. A full release matrix (132 cases / 389 metrics, no skips) and the new
`scripts/tui-startup-bench.py` measured both adapters on the same fixtures for the README
comparison.

| Observation | Status |
|---|---|
| TUI first content precedes GUI first paint on every fixture (6.7 vs 95 ms small, 26 vs 156 ms generated 100k, 185 vs 270 ms merge) | Measured; different boundaries (PTY text vs paint callback), documented in the report. |
| TUI 100k-line text pairs settle after ~1 s and the 100k-line merge after ~2 s of background CPU | Not investigated; cause untraced. Process CPU is 0.9–2.1 s per launch. Syntax parsing (321 ms per 100k-line file in components) and inline refinement are candidates. Profile first, then measure settle time and input feedback during settling before changing anything. |
| Many GUI navigation first-damage samples cluster at 15–17 ms on Xvfb, while merge accepts and file loads measure 4–8 ms | Observation only; cause not isolated. Physical-display latency remains unmeasured. |

## 2026-10-07 responsiveness and memory follow-up



| Experiment | Outcome |
|---|---|
| Find the 16 ms first repaint after a key (GPU display) | **Root cause found, not fixed in Lenz.** The key reaches Lenz in 0.3 ms and its render and paint take 2.1 ms. gpui at Zed `v1.22.0` draws again on key release but presents only on its X11 refresh tick. |
| Force `MESA_VK_WSI_PRESENT_MODE` to `fifo`, `mailbox` or `immediate` | Rejected: no change. Presentation mode is not the cause. |
| Patched gpui X11 client: request a frame for windows that just received key events | **Confirmed the cause.** First repaint 16.1 → 4.4 ms median. Experimental build only; where to fix it was left open. |
| `malloc_trim(0)` on the syntax worker after each parse | **Kept.** glibc kept a freed tree-sitter tree's pages in the worker arena. Settled RSS on the 100k-line pair: TUI 166 → 53 MiB, GUI 353 → 237 MiB; on the merge: TUI 282 → 96 MiB, GUI 471 → 288 MiB. Times unchanged within overlapping samples; the trim costs 1–4 ms on the worker. |
| `MALLOC_ARENA_MAX=1` or `glibc.malloc.trim_threshold` instead | Rejected: they recovered only 12–14 of about 100 MiB. |
| Soak: 1,122 GUI and 1,100–4,400 TUI file switches across 12 large files | No monotonic growth. The GUI is flat around 350 MiB; the TUI's 200-round quartiles are 172.8–173.5 MiB, drifting by 0.7 MiB, which this length cannot distinguish from allocator noise. |
| Large history (1.48M commits): profile before changing | **Implemented as demand-driven loading** (see the next row). Before it: Lenz settles at 221 MiB (about 150 B per commit); git's `--topo-order` walk peaks at 1.1 GB and costs about 7 s of CPU. Proposal: backpressure-driven loading, pending a decision on showing a lower-bound count. |
| Startup git work for `lenz-tui log` | **Fixed: start the log stream with the window.** The commit list waited for the sidebar inventory: a dozen sequential git queries (branches, remotes, tags, stashes, worktrees, conflict state, ref labels) on the repository worker. `lenz-tui log` took 15 ms to show content. The core now starts `git log` when the repository window opens; the inventory fills the sidebar and labels when it arrives and no longer restarts the stream (regression test `log_streams_before_the_sidebar_inventory_and_only_once`). First rows in 6 ms on the 500-commit fixture, DuckDB and Linux (previously 15, 34 and 138 ms). The trace showed 5 identical `rev-parse --show-toplevel` calls (an earlier note said 10, counting other `rev-parse` queries); they are no longer on the path to first content and were left alone. |
| Demand-driven history loading by backpressure | **Kept.** The reader stops 50,000 commits past the view, and git blocks on its pipe. Linux kernel, `lenz-tui log`: 231 → 27 MiB RSS and 8.5 → 0.5 s CPU. GUI: settled 10.8 → 0.68 s, heap 308 → 103 MiB plus 15 MiB of git heap. A first version asked for unlimited history while HEAD was still wanted and never paused; the demand is now rolling. |
| GUI log opening read the sidebar synchronously on the UI thread | **Fixed** by moving the reads to a background task. Kernel first paint 321–334 → 215–228 ms. Parity debt: the GUI ran its own opening sequence. **Resolved 2026-10-07:** it opens through `RepositorySession::open_loaded` and polls the session; log first paint (500 commits 111 → 110 ms, DuckDB 138 → 140, kernel 219 → 221) and settle (DuckDB 431 → 431 ms, kernel 674 → 672) unchanged (before, after, settle before, after). Sidebar sources on the session as well: 500 commits 111 → 109 ms, kernel 219 → 219 ms (before, after). With every repository workflow on the session, log key response is unchanged: selection 8.85 → 8.73 ms, up 8.71 → 8.45 ms, 60 samples each (before, after). |
| Key response on Wayland (headless sway, `WAYLAND_DEBUG` key → commit) | **Not affected.** Lenz 3.3 ms. The 16 ms delay is gpui's X11 backend only; the fix goes upstream (patch) rather than into a fork. |
| Duplicate `git status --untracked-files=all` on repository open (about 65 ms each on the 96k-file kernel checkout) | **Rejected: no visible effect.** Queuing the Uncommitted-changes job before the sidebar inventory left the time until the local diff appears unchanged (about 40 ms in both builds, `lenz-tui log`). The remaining cost is about 130 ms of background git CPU per open on very large trees; passing one status result between the two jobs would need new parameters through `repo::worktrees`, `local_changes` and `list_git`. Revisit on slow or cold storage. |
| Syntax parsing on a pool of three threads instead of one | **Kept, trading peak memory for speed.** Highlighting completes sooner: GUI 100k pair settled 1,089 → 701 ms, merge 2,246 → 1,063 ms; TUI 934 → 504 ms and 2,061 → 915 ms. Concurrent parses raise the peak (TUI merge 271 → 642 MiB) and settled residency by 2–22 MiB. Soaks level off without monotonic growth (TUI 67–71 against 56–60 MiB after 3 s idle), and more memory for speed was accepted on that condition. |
| Difference image built on demand instead of kept (two 4096×4096 PNGs) | **Kept.** One fewer 64 MiB buffer in both frontends and no image built at load: GUI first paint 216 → 177 ms and RSS 768 → 704 MiB; GPU-display PSS 364 → 300 MiB; TUI 92 → 64 ms and 202 → 138 MiB. A serial build made the first switch to Difference 8 → ~37 ms; parallel row bands bring it to ~8 ms. Not done: the GUI's duplicate RGBA/BGRA Sides (128 MiB), which would move pixel ownership out of the core. |
| Synthetic `Expose` to Lenz's own X11 window after key and mouse-button input (gpui presents at once after `Expose`) | **Kept.** No gpui change. First repaint after a key: GPU display 16.3 → 4.7 ms; software display 25.4 → 13.2 ms (external damage probe), browsing 15.6 → 5.8 ms. The suite probe's software-display Page Down stays at ~15 ms: rasterisation at its larger default window (9.3 / 13.2 / 15.0 ms at 1024×640 / 1440×900 / 1536×1000). Merge View Page Down 15.7 → 9.7 ms. Wayland unchanged (3.5 ms). Relies on gpui presenting after any `Expose`: re-measure GPU key response after each gpui upgrade. A newer gpui does not fix the delay (Zed `main` has the same structure), and gpui has no public present call. |
| Changed words drawn in the theme's plain foreground instead of syntax colors (GUI) | **Kept; a readability fix with no measured cost.** On the dark theme, syntax colors on a changed-word fill measured 1.1–1.9:1 contrast (strings 1.1:1); the GUI's native repository check could not read such a word, and failed on every build. Changed words now use the plain foreground; the fill stays, and the terminal, which underlines changed words without a fill, is unchanged. Key response on the GPU display: Page Down 4.78 → 4.72 ms, next change 4.74 → 4.75 ms, 174 samples each (before, after). The native check also reads the pane three ways, since no single preparation reads all of its screens; the full native suite passes 3 rounds in both frontends. |

## 2026-10-08 security, reliability and performance audit



| Experiment | Outcome |
|---|---|
| Dense local token ids for every gap `compare_smart` diffs (gix sizes its tables by the largest id) | **Kept.** A file with many small changes was quadratic: 200k lines with 20k changed lines 0.63 → 0.15 s; 600k lines with 60k changed 0.88 s (3.5–3.9× per doubling before, 2.1–2.8× after). Hunks are identical by construction; the corpus and IntelliJ suites pass. |
| Count punctuation in `refine`'s token cap, as `merge::cost` does | **Kept.** A single line of 8M brackets passed the cap as "2 words"; the delimiter matcher then ran an LCS over it. |
| Compare each distinct pair of mapped Markdown spans once per projection | **Kept.** Hunks inside one multi-line image placeholder each compared the whole placeholder: O(hunks × placeholder) on the worker. |
| Binary search of a Markdown block's runs per TUI cell; word selection on the clicked line only | **Kept.** Linear scans of up to 48k runs per cell, and O(document) segmentation per double-click. |
| Conflict stages read through one batch stream with a bounded read (8000-byte head over `LARGE`, rest streamed past) | **Kept.** A multi-gigabyte conflicted binary no longer aborts on allocation. A first version used a second `--batch-check` process and cost +9–16% on `tui/merge/conflict-list-open`; the single-stream version replaced it (see the audit's benchmark table). |
| `GIT_TERMINAL_PROMPT=0` / `GIT_OPTIONAL_LOCKS=0` as env on every git spawn | **Rejected.** Any `Command::env` makes std copy the whole parent environment per spawn: 467–493 → 555–561 µs for `git --version` with 248 variables, no difference with a minimal environment. Replaced by the `--no-optional-locks` argument everywhere and the prompt guard on the PR fetch only. |
| Bidi-control replacement in both frontends, worker `catch_unwind` | Robustness changes; no measurable cost. |
| `overflow-checks = true` in release and dist | **Kept, user-approved tradeoff.** Engine benchmarks off/on back to back: word 34.4 → 35.0 ms, char 57.7 → 58.3 ms, merge 63.6 → 64.0 ms, tokio files 45.4 → 46.7 ms, split 17.2 → 17.3 ms; 0–5%, about 1.5% on average. A wrapped range in a save path now aborts with a report instead of writing wrong bytes. |
| Repository-config driver overrides (`git config --show-scope` once per directory) | **Kept.** 0.78 ms median per repository directory, once per process. |
| Cap combining marks at 30 per character when drawing | **Kept after measuring.** cosmic-text 0.19 shaping, 9,900 marks on one character: 7.5 ms a line, 381 ms a screenful of 50; at 30 marks 0.6 ms. Check cost on ordinary text 1.1 ns per character. |
| GUI rendered Markdown layout shaped on a background task with its own `WindowTextSystem` | **Kept.** Resize first feedback on the medium fixture 51.6 → 6.4 ms median (worst 171 → 8.7 ms), repaired collector, two interleaved rounds. The window's own text system was rejected for this: a background insert into its per-frame layout cache would shift the indices gpui replays layouts by. |
| Markdown GUI collector: switch presentation through the View group | **Fixed.** The menu reorganisation moved Source/Rendered under View; the old Home, Down, Return opened Search, so the OCR check failed on every binary. |
| GUI rendered Markdown: rebuild the layout only after the pane widths hold for 100 ms | **Kept.** Removes the per-frame 53–152 ms reshape during a resize drag; measured in the background-layout row. |

## 2026-10-08 settings file and last position



| Experiment | Outcome |
|---|---|
| Look up the repository root and saved place on every TUI open | **Rejected.** Two `git rev-parse` per `App::open`, including plain-file comparisons and each new view: first paint 2.9 → 6.6 ms, opening 12 views 0.5 → 10.2 ms. Now only eligible launches look, once. |
| Detect an operation in progress with `conflicts::list` (`git status`) before reading the place | **Rejected.** About 65 ms on a 96k-file checkout for every plain launch. Replaced by `git ls-files -u` after a valid place file is found. |
| Settings and place after the fix, quick profile | **No reproducible regression.** Engine metrics on untouched code agree within 1% across five runs. Interleaved A/B of the TUI binaries: first paint 2.64–3.13 ms baseline vs 2.76–3.63 ms branch, key feedback 0.36–0.77 vs 0.37–0.62 ms. |
| 4K onion blend between runs | **Inconclusive, not a code effect.** Unchanged code measured 21–40 ms on the baseline commit and 29–41 ms on the branch across runs; memory-bandwidth bound under background load. |
| GUI font metrics as functions of the configured size (about 195 uses) | **Kept.** A `OnceLock` read per call; GUI tests and the quick profile show no change at the default size. |

## 2026-10-08 toolbar, command palette and Focus

| Experiment | Outcome |
|---|---|
| Commit offset as a parallel `Vec<i16>` beside the log rows | **Rejected.** +6.4 MiB resident and +4.9% layout on a million commits. |
| Offset packed into the row's time (7 low bits, quarter hours) | **Kept.** Layout unchanged; +2.4 MiB remains from the larger parsed `Commit`. **Accepted by the maintainer** as the cost of showing commit times. |
| Toolbar slots, header switch and scope built every frame | **Kept.** First-damage after page-down / next-change matched the baseline in alternating runs (5.6–6.3 ms both). A first, sequential run suggested +30% and did not repeat. |
| Raised popup colours computed from the theme on each paint | **Kept.** Only while a popup is open; no measurable effect. |

## 2026-10-10 About logo in foot



| Experiment | Outcome |
|---|---|
| Precomputed indexed artwork, Sixel encoding only while About is visible, bounded Linux launcher detection for generic TERM | **Kept.** Detailed artwork in foot, no new dependency or capability-query wait. About opening adds 0.3–0.4 ms in repeated pairs; final Lenz RSS +0.08 MiB. Native Lenz/foot residency plateaus through repeated display. |
| Use `Terminal::clear` to remove Sixel pixels on dismissal | **Changed.** Its cursor-query round trip is unnecessary with a hidden cursor; clear the backend directly and repaint the previous frame. |
| First private repeat-open check | **Invalid harness.** Foot's terminal replies were not forwarded across the nested PTY. Corrected harness passes; no application change was inferred from that failure. |

## 2026-10-09 Markdown reading view, part 1

| Experiment | Outcome |
|---|---|
| Obsidian extras in the shared parser (highlights, tags, callouts, front matter, wiki links, footnotes) | **Kept.** About +1 ms on a 6–7 ms medium parse. |
| Reading style: proportional body font (Noto Sans here) two pixels larger, centred ~70-character column | **Accepted by the maintainer** (2026-10-09). Preview layout +29% (medium 233 → 300 ms, small 117 → 150 ms, background task). |
| Liberation Sans instead of Noto Sans as the body font | **Measured, not applied.** About −35 ms on medium: smaller OpenType tables make HarfBuzz plan compilation cheaper. |
| Reuse the shaped line for rows that need no wrapping | **Kept.** −10…15 ms on medium; the line was shaped twice, also in the baseline. |

## 2026-10-09 Markdown Inline view



| Experiment | Outcome |
|---|---|
| Inline arrangement (word diffs of changed blocks) on the projection worker for every Preview | **Kept.** Side by side unchanged (medium ~300 ms, small ~150 ms). |
| Inline layout in one pane | **Kept.** 5–8% faster than side by side: one pane shaped. |
| Remembering an Inline scroll position from the first new-side text instead of the top row | **Rejected.** Was a guess at an End failure that turned out to be the workload's leftover caret; no measurable or behavioural effect. |

## 2026-10-09 Markdown reading view in the TUI



| Experiment | Outcome |
|---|---|
| Rows carry document side, change mark and an inline label tuple | **Changed.** +0.5–1 MiB peak on the medium fixture (rows 72 → 88 bytes). |
| Boxed row label | **Inconclusive alone.** Peak still ~+1 MiB. |
| `u32` block and marker indices on rows | **Kept.** Rows back to 72 bytes; peak 39.4–40.3 vs 40.8–41.0 MiB baseline, settled lower; timing unchanged. |
| Refine every change block while the Preview is shown (batches of 256 on the worker), not only near the Source viewport | **Kept.** Word outlines everywhere; medium Preview completion unchanged (275–283 ms warm). |

## 2026-10-09 TUI toolbar and palette catch-up



| Experiment | Outcome |
|---|---|
| Toolbar items, their disabled reasons and the pane-header switch rebuilt from the shared catalog every frame | **Kept.** Frame cost unchanged (image ~224–243 µs, text ~83–89 µs per full frame, both builds); startup, key and resize first bytes and memory within noise. |
| images-4k first content +3 ms in the interleaved suite | **Inconclusive → not reproduced.** Every round ran the baseline first; 20 alternating launches put the branch 3 ms faster. |

## 2026-10-09 TUI parity gaps



| Experiment | Outcome |
|---|---|
| Copy the comparison's cells every frame in repository views, for the 200 ms swap hold | **Rejected.** About 7 µs on a ~150 µs frame (≈5%). |
| Copy them only while a Change Set is pending | **Kept.** The event loop always draws after the click that asks for one; zero cost otherwise. |
| Hold the history log's last visible rows (one `Vec<Line>` clone per frame), like the GUI's held frame | **Kept.** Startup, key and Preview timings unchanged. |
| Markdown images decoded in the background, drawn as half-block cells or kitty placeholders | **Kept.** No Preview timing change; images within the shared `IMAGE_BYTES` budget. |
| Apparent +1 MiB resident at startup in every case | **Inconclusive → not reproduced.** File-backed executable pages of one copy of the binary; re-copied, the gap was +0.1–0.3 MiB on small cases. |

## 2026-10-09 Overview and Focus (phases 1–2)



| Experiment | Outcome |
|---|---|
| Focus toolbar (more buttons, a per-frame whitespace label), Selection Title per frame, PR tabs in the header switch | **Kept.** Startup and settle unchanged; interaction differences in the first run did not repeat in three alternating rounds. |
| Apparent +1.6 MiB resident at startup in every case | **Inconclusive, not attributed.** Stable per binary but non-monotonic across bisect builds (core-only commit +2.7 MiB, toolbar commit +0.6 MiB); matches the earlier file-backed-page effect. |

## 2026-10-10 GUI/TUI toolbar and Source highlighting parity



| Experiment | Outcome |
|---|---|
| Shared edit-toolbar visibility; TUI changed-word backgrounds and merge-state colors | **Kept.** Three registered-suite repetitions and native GUI/TUI workflow replay pass. Small GUI first paint 106 → 107 ms; 100k-line TUI first content 28.21 → 28.56 ms in eleven alternating pairs. |
| Initial TUI +2.86 ms and small GUI +5 ms opening differences | **Not reproduced.** Eleven-pair repeats overlap; GUI repeat mean is lower. No startup slowdown inferred from the initial batches. |
| Source scrolling memory stress | **Stable sampled RSS.** 30.31 / 30.38 seconds, 369 / 370 cycles, 55.86 / 55.99 MiB. Candidate timing overlaps the tail of correctness checks; no isolated stress timing or long-term leak claim. |
| Merge peak median +5 MiB | **Inconclusive as regression evidence.** Five-pair sample ranges overlap substantially (554.52–593.55 vs 561.73–594.20 MiB); no retained allocation added. |
| Broad terminal benchmark resize repaint | **Inconclusive harness.** Fails on the saved baseline. Query-aware paired opening/input probes and native resize/dismissal checks pass. |
| Native collector's old menu/Markdown labels, PR alias and repository oracle | **Corrected.** Workload version 4 targets current controls, named headers and completed fixture content; Python collector tests and all six production scenarios pass in both adapters. |

## 2026-10-10 Conflict-only icon toolbar follow-up



| Experiment | Outcome |
|---|---|
| Remove ordinary comparison edit buttons, retain commands/shortcuts; gear-only Diff and conflict edit icons | **Kept.** Core/adapter CI, six-theme icon mouse targets and narrow constructor checks pass. |
| Floppy-disk emoji for Save | **Replaced.** GUI merge one-second RSS/peak 298.4/816.0 → 303.0/820.1 MiB in five alternating pairs, consistent with added font work. |
| Monochrome arrow-to-bar Save icon | **Kept.** GUI merge first paint 271 → 268 ms, one-second RSS 301.4 → 298.8 MiB, peak 816.0 → 816.5 MiB in five alternating pairs. |
| Early TUI 100k-line RSS difference | **Not retained growth.** The 0.5-second boundary catches transient syntax allocations; four three-second exact smaps pairs give RSS 56.061 → 55.980 MiB and anonymous PSS 44.855 → 44.840 MiB. |

## 2026-10-11 First native macOS run of the current build

Apple M2, macOS 27.0, `perf-suite.py --profile full --native`, at 5c50c62 plus the Mac test fixes. The suite passed; the startup merge case now passes a common base.

| Experiment | Outcome |
|---|---|
| TUI RSS on 100k-line inputs about 5× Linux (generated 253 vs 55 MiB, unrelated 394 vs 56, merge 578 vs 115; small and 4K images match) | **Freed-memory hypothesis rejected.** `malloc_zone_pressure_relief(NULL, 0)` after each syntax parse (the macOS counterpart of the glibc `malloc_trim` call) left startup RSS unchanged in both frontends (GUI generated 100k 345.6 → 346.1 MiB, merge 680.9 → 677.0; TUI resident-100k 107.1 → 107.2), so the memory is live. TUI merge cancel-settled fell 140.1 → 88.9 MiB, but GUI merge first paint rose 385 → 413 ms, load 162 → 185 ms and CPU 2.60 → 2.83 s, and TUI PTY workflows 6–17%, in one three-sample run two hours apart. Reverted. The TUI tabs bench's initial RSS is 72 MiB on macOS vs 7.4 MiB on Linux; unexplained. |
| TUI repository workflows 5–17× Linux (repository-ready 220 vs 24 ms, blame-ready 50 vs 2.9, search-stress 36 vs 6.5) | **Known macOS cost, after 0.0.1.** Each git process costs ~20 ms there and these workflows start several; batching inventory queries or a persistent git process would address it. |
| TUI comparison first frame ~30 ms on macOS vs ~6 ms for repository/About and on Linux | **Kept.** Second Mac run: GUI load 20–38% lower in every file case (small 47 → 29 ms) and first paint 6–8% lower (small 251 → 235 ms); TUI first frame not re-measured. strace on Linux: four git processes ran before the first frame of a file pair (`--version`, the config trust query, one `rev-parse` per argument), ~1.5 ms each here and ~20 ms each on macOS (`git --version` measured 21 ms there). The two `rev-parse` calls are one `cat-file --batch-check` now, and none of the four runs when no directory above holds a repository: outside a repository the Linux first frame came 1.6 ms after exec with no git process. Inside one, three remain. Drawing a frame before parsing would remove them all; not done for 0.0.1. |

## 2026-10-11 macOS memory: what `ps` counted, what libmalloc keeps, and the syntax arena

Apple M2, macOS 27.0 (26A428), release builds: `f361ada` (before) and branch `mac-memory` (after), fixtures from `target/perf/mac-full-2`. Tools: `footprint`, `vmmap`, `heap`, `malloc_history` under `MallocStackLogging=full`, `proc_pid_rusage`, plus C microbenchmarks against libmalloc. Raw tool output, microbenchmark sources, paired samples and executable hashes are under `target/perf/mac-memory/` (`inspect/`, `ab/`, `bin/SHA256SUMS`). The Linux reference is the same fixture and source built for linux/arm64 in Docker (`rust:bookworm`, glibc 2.36) on the same machine, read from `/proc`; the earlier Linux desktop numbers in the previous section were not re-measured.

### Where the 254 MiB went (TUI, generated 100k pair, 3 s after first frame, before)

| Component | MiB | How it was identified |
|---|---:|---|
| Live heap: 186k blocks, 39.6 MB (185k per-line `String`s of the two documents 8 MB; texts, line indexes and diff vectors ~30 MB in blocks ≥ 200 KB) | 38 | `heap`, `malloc_history -callTree` |
| Dirty pages in partially used small regions (fragmentation around the live blocks) | 23 | `vmmap` |
| Dirty pages in 46 *empty* 4 MiB small regions: freed, about half of each region still dirty, never reclaimed (unchanged at 20 s) | 76 | `vmmap` per region, `footprint` |
| Freed pages libmalloc marked reusable (`MADV_FREE_REUSABLE`): counted by `ps`/resident size, excluded from the footprint, never reclaimed without memory pressure | 123 | `footprint` "Reclaimable" |
| Clean binary text and shared libraries | 5 | `footprint` |

`phys_footprint` 122 MB, lifetime peak 256 MB, `ps` RSS 254 MiB. The peak (`malloc_history -highWaterMark`) was 244 MB, 175 MB of it tree-sitter nodes (`ts_parser__reduce`, 1.97 M allocations) and 24 MB other malloc. The same binary's live data is the shared core's: nothing differs structurally from Linux.

Linux, same fixture (Docker arm64): VmRSS 57.2 MiB = 46.6 MiB anonymous heap in glibc's worker arenas after `malloc_trim` (`[heap]` itself 0.1 MiB) + 8.9 MiB binary text + 1.6 MiB libraries; VmHWM 266 MiB. Same peak, same live set; the gap is entirely what each allocator keeps after the parse trees are dropped.

### Experiments

| Experiment | Outcome |
|---|---|
| Is the metric comparable? All collectors read `ps -o rss` on macOS (`perf_support.process_stats`, the in-process `perf::rss_mib`). C microbench, 2 M × 88 B malloc/free: `ps` RSS 186 MiB after the frees, `phys_footprint` 2.0 MiB; a freed 64 MiB buffer stays at 65 MiB in both (large cache). | **Kept: workload version 5.** macOS `rss_mib` is now `proc_pid_rusage` `ri_phys_footprint`, `peak_rss_mib` the kernel's lifetime maximum (previously sampled), `resident_mib` keeps the `ps` value. In-process probes use the same definition through `lenz::memory_probe` (Linux: VmRSS). |
| `tui/tabs/initial` 72 MiB on macOS vs 7.4 on Linux | **Explained and kept: sample moved.** The test freed its 64 MiB 4K pixel buffer just before sampling; libmalloc's large cache keeps it charged. `MallocLargeCache=0`: initial 72.2 → 8.2 MiB, settled after dropping all views 525 → 13.4 MiB (two runs each, identical). The cache is set at libmalloc initialisation (environment only) and `malloc_zone_pressure_relief` returns 0 against it, so there is no in-process control; the sample now precedes the fixtures. Image workloads on macOS therefore still carry freed 64 MiB buffers in the footprint until memory pressure. |
| `malloc_zone_pressure_relief` (previous section, not retried in Lenz) | **Rejection stands, for a different reason.** In every microbench it returned 0 and changed neither the resident size nor the footprint: libmalloc had already marked the freed small pages reusable, and nothing it does reaches the dirty halves of the empty regions or the large cache. |
| Dedicated malloc zone for tree-sitter via `ts_set_allocator`: persistent zone, or one zone per parse destroyed afterwards | **Rejected.** Footprint after two concurrent 100k parses: default 92.5 MiB, persistent zone 94.0, per-parse zone destroyed 91.8 (all 2 M tree-sitter allocations counted inside the zones). `vmmap` showed the destroyed zones' empty regions under the default zone afterwards; the C check of `malloc_destroy_zone` (215 → 2 MiB) did not carry over. |
| libmalloc retention microbenches: free order (forward, reverse, shuffled, strided), cross-thread free, concurrent threads, interleaved survivors, mixed sizes with realloc | **Inconclusive on the mechanism.** Uniform patterns return everything (footprint ~2 MiB); freeing on another thread kept 17 MiB; interleaved survivors pin every page as expected. None reproduced the half-dirty empty regions, which only tree-sitter's teardown produced: deterministic, 83–89 MB after the *first* teardown of two concurrent parses, 24–40 MB after a second round reused the pages. Sequential parses: 15.6 MiB after two parses but 760 vs 450 ms, a latency tradeoff not taken. |
| Per-parse syntax arena: tree-sitter allocates from an anonymous mapping that `parse_now` unmaps when the parse ends (`crates/app/src/syntax_arena.rs`). Measured first: one parse mallocs 89 MiB with 88.5 MiB maximum live and 3 MiB of reallocs, 2 M frees all at teardown, so a bump allocator adds no peak. | **Kept.** Five alternating pairs per case on an idle machine, release builds, physical footprint 3 s after the first frame or paint (run 2; run 1 agreed within 1% on every memory figure and is kept as `ab-run1/`). TUI, `tui-startup-bench.py` (`resident_mib` is the old `ps` number for reference): generated 100k 121.8 → 57.9 MiB (resident 255 → 68), unrelated 100k 134.2 → 95.5 (396 → 106), merge 321.0 → 96.4 (580 → 107); small, images, repository, About unchanged (±1%). Peaks unchanged (generated 256 → 264, +2.9%: the mapping is fresh pages where libmalloc reused some). First frame and first content within ±2% on every case. GUI, `startup-bench.py --native`: generated 100k 209.2 → 139.0 MiB (resident 346 → 155), unrelated 223.4 → 177.9, merge 411.0 → 202.4, small 88.6 → 88.2, 4K images 457.8 → 457.6; load 47–50 ms either way; first paint generated 289 → 287 ms, unrelated 342 → 339, images 320 → 312, small 220 → 232 (+5.5%, no syntax parse in that case) and merge 382 → 392 (+2.6%) — see the ten-pair recheck below. In-process: `syntax/parse` 278.7 → 270.0 ms (−3%), `syntax/query-compile` unchanged, `tui/resident-100k` 107.2 → 100.4 (now a footprint). The removed `ps` fork inside timed sections shows as `tui/tabs/close-ready` 5.96 → 0.50 ms and `open-4k-ready` 65.4 → 55.9; those were measurement cost, not rendering. Linux (Docker arm64, glibc) generated 100k TUI, three runs each: 54.7 → 54.7 MiB at 3 s (glibc already returned the tree through `malloc_trim`; the call stays), VmHWM 267 → 276 MiB (+3%, the mapping is fresh pages). Unrelated pair 53.5 → 53.5 MiB (peak 408 → 405), merge 120.8 → 113.1 (peak 640 → 633), two runs each. After the change the Mac merge (96 MiB) sits below Linux and the generated pair matches it (58 vs 55); the unrelated pair still reads 95 MiB on macOS against 53 on Linux, so some other transient burst of that case (its word and character refinement) is retained the same way and is not yet attributed. |

Ten-pair recheck of the two GUI cases whose first paint moved in the five-pair run: small 222.5 → 215.5 ms (−3%, samples 211–230 vs 213–233) and merge 379.5 → 379.5 ms (375–389 either way), memory 414 → 185 MiB; the earlier +5.5% and +2.6% were noise, as the small case (no syntax parse) suggested.

Still open:

- **The libmalloc mechanism** that leaves about half of a first teardown's pages dirty is unexplained; it is now avoided for parse trees, not understood. Any other large transient burst (a huge diff's working arrays, decoded images) can still show it. The microbenchmark sources are kept under `target/perf/mac-memory/inspect/` for the next attempt.
- **libmalloc's large cache** keeps freed buffers of several MiB charged until memory pressure: the terminal independent-views test settles at 518 MiB after every 4K view is dropped (13 MiB with `MallocLargeCache=0`), and the GUI's 4K image cases carry it too. The only control is the environment at process start; a re-exec is not worth it for a cache the kernel reclaims under pressure. Image memory on macOS therefore compares to Linux only at the peak.
- **Peaks are unchanged**: tree-sitter still builds ~90 MiB per 100k-line side and the three-way merge parses three sides at once (TUI peak 588 MiB). Smaller peaks need a different parse strategy (ranges, or a leaner tree), which changes highlighting semantics and is not for 0.0.1.
- Measured on one Mac; the Linux desktop in the previous section was not re-measured, and the Linux reference here is an arm64 container on the same machine.
- `scripts/ci-local.sh` on this Mac: the GUI adapter step failed eight `gui_` tests on the unchanged tree. Fixed in the follow-up commit: five native-text tests built gpui's macOS platform on a libtest worker thread ("Mac platform not created on main thread"), and three compared `/var` temp paths with git's `/private/var` toplevel. The gate now finds Xcode's Metal compiler when `xcode-select` points at the Command Line Tools.

## 2026-10-11 macOS: a cancelled `git mergetool` merge exited 0

The release blocker from the first Mac run reproduced on the current build: with
`mergetool.lenz.trustExitCode true`, quitting an un-Done Merge View (⌘Q, or the quit request
`NSRunningApplication.terminate` sends) made `git mergetool` report success and stage `f.txt` with its
conflict markers (no unmerged index entries left, a `.orig` beside it). A plain `lenz merge` quit
exited 0; the README promises 1.

Cause: gpui's macOS `quit` sends `[NSApp terminate:]`, and AppKit ends the process with `exit(0)`
after `applicationWillTerminate`, so `gui::run` never returns and its
`ExitCode::from(merge_view::exit_code())` was unreachable there. The tracked code was right (1 until
Done); only the process exit lost it. Linux returns from the event loop, so it was unaffected. The
same unreachable tail held the repository chooser's restart inside the chosen repository, so on
macOS choosing a repository would close Lenz instead (same mechanism; not driven by hand, since
choosing needs input automation this Mac does not grant).

Fix: `gui::finish_on_terminate` registers a quit observer on macOS whose future runs the launch's
finishing step (the merge code, or the chooser's re-exec) and exits with its code. gpui collects quit
observers' futures, tears down the windows and then awaits them, so this runs exactly where AppKit
would have exited; the PR-refs cleanup observer does its work synchronously before any future is
polled. `scripts/check-mergetool-cancel.py` drives a real `git mergetool` in a disposable repository
and quits Lenz as ⌘Q does: it failed before the fix (exit 0, path staged) and passes after (exit 1,
path still unmerged, file unchanged). Also checked after the fix: plain `lenz merge` quit exits 1, a
comparison quit 0, the chooser quit with nothing chosen 0. Not automated: Done (needs input), and a
chooser choice. The TUI returns its code from `main` and has a unit test for the cancelled merge.

## 2026-10-11 macOS: libmalloc's large cache and a mapped-block allocator

After the syntax arena the unrelated 100k TUI pair still read 95 MiB on macOS against 53 on Linux.
`vmmap` 3 s after the first frame: 42 MB live in all zones, about 20 MB fragmentation in partly used
small regions, and 31 MB in four "Malloc Large (empty)" regions, freed multi-MiB working buffers.
The independent-views test's 518 MiB after closing every 4K view is the same cache. A C check: four
freed blocks totalling 104 MiB stayed fully in the footprint, and `malloc_zone_pressure_relief`
(`NULL` or the default zone) released 0 bytes. Only `MallocLargeCache=0` at process start controls it.

`crates/app/src/large_blocks.rs` is a macOS global allocator in both binaries and the core test
binary: blocks of 1 MiB and up with up to page alignment are `mmap`ed and `munmap`ed on free; at most
four freed mappings and 16 MiB in total are kept for reuse by an allocation of the same page-rounded
size; everything else goes to the system allocator. Zeroed large allocations take fresh pages untouched.
All workspace tests run on it (662 core, 257 TUI). Paired release runs, five alternating pairs each,
against `2e85730`; raw samples and executable hashes in `target/perf/large-blocks/`:

| Experiment | Outcome |
|---|---|
| Re-exec with `MallocLargeCache=0` | **Not tried.** Every launch would pay an exec and dyld again. |
| 1 MiB threshold, no reuse | **Superseded.** TUI unrelated 95.4 → 59.3 MiB, generated 57.6 → 47.8, merge 96.1 → 81.6; four 4K views closed 518 → 5.7; `tui/resident-100k` 100 → 53; merge cancel settled 106 → 44. But merge accept/undo/redo 35.2 → 43.5 ms (+23%), merge first content +10%, closing a 4K view 0.5 → 2.0 ms, sustained cycle +4.4%, 4K decode +4.3%. |
| 4 MiB and 16 MiB thresholds | **Rejected.** Merge timing near baseline (+3%, +2%) and the 4K win kept, but TUI startup memory rose above baseline at 4 MiB (generated 57.6 → 71.8, merge 96.3 → 115.4): a `Vec` growing across the threshold leaves its old block in libmalloc's cache. |
| 1 MiB threshold with a 16 MiB, four-slot same-size reuse cache | **Kept (user-approved tradeoff).** Startup footprint: TUI unrelated 95.4 → 66.7 MiB, merge 96.6 → 92.0, generated 57.7 → 56.2; GUI unrelated 179.7 → 152.2, merge 204.2 → 194.2, generated 141.0 → 142.7; small and images unchanged. First paint and first content within ±3% everywhere; GUI merge load 171 → 177 ms. In process: four 4K views closed 518 → 6 MiB, merge cancel settled 106 → 60, merge stress 120 → 89. Costs: merge accept/undo/redo 35.7 → 40.9 ms (+15%), closing a 4K view 0.5 → 2.2 ms (unmapping 64 MiB). Peaks unchanged except TUI merge +2.6%. The committed build (two `expect`s replaced, so not byte-identical) was rechecked with ten more pairs: `tui/merge/open-100k` 159.6 → 166.9 ms (+4.6%; ranges 155–174 vs 162–173), accept/undo/redo 35.7 → 41.3 ms (+16%; 35.2–35.8 vs 40.9–41.7), merge cancel settled 106 → 52 MiB, 4K views closed 518 → 6 MiB. |

Remaining merge cost is most likely `Vec` growth across 1 MiB (each doubling maps and copies where
libmalloc can grow in place); growing a mapping in place with a fixed `mach_vm_allocate` after it is
the untried next step. The first paired run hung for 30 minutes on a baseline TUI stuck exiting
(`E`): a macOS process exiting with unread terminal output waits for it to drain, and the probe had
stopped reading. `TerminalProbe.close` now drains while it waits and hangs up the terminal as a last
resort; a collector test reproduces the hang.

## 2026-10-12 lenz-content extraction (code-reader ticket 01)

Decoding, line offsets, highlighting and the syntax arena moved unchanged into `crates/content`; `lenz` re-exports them. Full suite, Linux (Ryzen AI MAX+ 395), `--ui off` for lack of Xvfb, before = `main` 12b682b in a separate worktree, after = the extraction, run back to back on an idle machine (`target/perf/01-before`, `target/perf/01-after`, workload version 5 for both).

| Finding | Evidence |
|---|---|
| No change from the extraction itself | `syntax/parse` +1.8%, `syntax/query-compile` +3.5% (three samples each, overlapping), `syntax/retained` identical, `syntax/visible-spans` −19% (microsecond-scale), `decode/*` −2%; TUI PTY peak/settled RSS +0.5%/+0.2%; stress RSS timeline −0.5%. n=3 TUI workflow rows moved ±5–28% with overlapping ranges, and `tui/merge/cancel-queued-200` was already bimodal before (0.4, 0.6, 164 ms). |
| `image/4k-blend` +24% is code layout, not code | Six alternating runs of each test binary reproduced it (before 20–28 ms, after 29–35 ms). `perf stat`: identical instructions (4.654 G) and page faults (~4.4 k). `images::blend` is byte-identical in both binaries but starts at 16 vs 48 mod 64. Rebuilt both with `-C llvm-args=-align-loops=64`: before 28.4–34.4 ms, after 29.7–33.7 ms. The baseline's layout was the fortunate one; any unrelated change can move it. |
| Small TUI test-binary residency shift | `tui/about/reopen-resident` 10.9 → 11.4 MiB in six alternating runs (≈ +0.3–0.4 MiB); the shipping TUI's PTY RSS did not move beyond noise. Not attributed further. |

Unverified: GUI startup and interaction workloads (no private Xvfb installed), native macOS. On macOS the moved syntax/decode workloads and the arena memory test now run on the system allocator rather than `LargeBlocks` (workload version 6).

## 2026-10-12 shared themes (code-reader ticket 02)

Themes moved into `lenz-content` with caller-supplied paths and overrides; no theme logic changed. Full suite, Linux, `--ui off` (no Xvfb), before = ticket 01's tip 81b90d6 in a separate worktree, after = the extraction, back to back (`target/perf/02-before`, `target/perf/02-after`, workload version 6).

| Finding | Evidence |
|---|---|
| No change from the extraction | TUI render, chrome, About, PTY and memory rows within noise or overlapping; theme colour helpers now cross a crate boundary without LTO in `release`, with no visible render cost. Stripped `lenz` +136 KB (67.03 MB). |
| `image/4k-blend` +37% and `search_session.paint_100_visible_lines_linear` +10% are layout | Both in untouched code. Blend: identical instructions (4.654 G); `images::blend` starts at 0 mod 64 before, 48 after (48 was also the slow layout in ticket 01). With `-C llvm-args=-align-loops=64` in both trees: blend 29.1–34.9 vs 29.5–35.0 ms, paint 0.320–0.374 vs 0.336–0.367 ms. The same before-binary source measured slow in ticket 01's after-run from a different directory, so the 4K blend median is layout-bound to ±30% on this machine. |

Unverified: GUI startup, interaction and theme-switch timings (no private Xvfb); native macOS.

## 2026-10-12 shared pane presentation (code-reader ticket 03)

`lenz-gpui` takes the comparison pane's numbered-row painting, line shaping and pointer hit-testing; the
display transforms (tabs, hidden characters, mark cap, long-line cut) move to `lenz-content::display`. Full
suite, Linux, `--ui off` (no Xvfb), before = 818a972 in a separate worktree, after = 2ffea44 and again at
15d9514 (one scan for a drawn line's cut instead of two), back to back (`target/perf/03-before`, `03-after`,
`03-after-final`).

| Finding | Evidence |
|---|---|
| No change from the extraction in the measured workloads | Every row overlaps the baseline or moved within noise. The GUI paint path itself is not measured without a private display. Stripped `lenz` 67.04 MB (+5 KB). |
| `syntax/parse` +4% in the first after-run is layout | `lenz-content`'s test binary: 279–285 vs 291–303 ms in five alternating runs, identical instructions (4.840 G), L1 i-cache misses 2.0–2.2 M → 6.0 M. Tree-sitter's code moved when `display.rs` was linked in; no parse code changed. |
| `merge/open` +12% (n=3) in the final run is noise | Six alternating runs: 149.1–161.6 ms before, 149.6–162.7 after, same instruction counts. |

Unverified: GUI startup, interaction and paint timings (no private Xvfb); native macOS.

## 2026-10-13 shared fuzzy ranking (code-reader ticket 04)

`navigator::score`/`rank` moved to `lenz-content::fuzzy` unchanged (plus `score_lowered` for the reader's
pre-lowercased inventory). Full suite, Linux, `--ui off`, compared with `03-after-final` (identical prior code,
measured the day before on the same machine): every row overlaps except `syntax/parse` +4.4% (282–292 → 295–302
ms) and `syntax/visible-spans` −6.6%, both in `lenz-content`'s test binary. This is the layout effect recorded for
ticket 03: adding a module to that crate moves tree-sitter's code, with identical instruction counts. The shipped
binaries are linked differently and their workloads did not move. Unverified: GUI timings (no Xvfb), native
macOS.

## 2026-10-13 compact declarations (code-reader ticket 08)

`lenz-content::highlight` gained `declarations_while`, run on the existing three syntax workers (the worker
loop is now generic over the job's result; panic, reply and `release_freed_memory` behaviour unchanged). Only
compact records leave the arena; the ignored test
`declaration_extraction_returns_the_trees_memory_to_the_system` runs alone in `ci-local.sh`. Full suite,
Linux, `--ui off`, `08-after` against `04-after`: interquartile-separated shifts were `tui/tabs/close-ready`
0.94 → 6.7 ms and `tui/tabs/open-4k-ready` 52.5 → 66.9 ms (image tabs; no syntax code involved). Interleaved
reruns of the `d5971fb` and `e1a2b2b` test binaries gave the same values for both (open 62–72, close 6.0–8.2
ms), so this is machine state since the baseline, not the change; a later baseline should be re-recorded.
`image/4k-blend` +72%, `search_session.paint_100_visible_lines_linear` +11% and
`tui/pty/workflow/repository-ready` +10% stay within the `03-before` range (the layout effect recorded for
ticket 03). The follow-up `f5b7bc5` touches only declaration queries, which no suite workload runs.
Unverified: GUI timings (no Xvfb), native macOS.

## 2026-10-13 shared single-image decoding (code-reader ticket 17)

Single-image detection/decoding moved to `lenz-content::image` and texture/checkerboard/atlas-release helpers
to `lenz-gpui::image`; Lenz keeps comparisons. `image`/`resvg` were already built (same versions, a subset of
GPUI's features), so nothing new compiles. A fresh baseline (`17-before`, same machine, the earlier image-tab
drift gone) against `17-after`: improvements or overlapping rows, except three interquartile-separated shifts,
each checked with the previous and new release binaries interleaved: `image/4k-difference-image` +15% (n=3;
interleaved 3.76–4.45 vs 3.89–4.54 ms: noise); `tui/scroll-render-100k` +6% (interleaved 0.186–0.191 vs
0.191–0.198 ms, a consistent ~2%, with identical instruction counts, 3.512e9 both: code layout, as recorded for
ticket 03); `tui/pty/settled-rss` +5% (bimodal ~50.6 or ~53.3 MiB in both builds: high in 6 of 10 runs before
and 5 of 10 after: noise). The follow-up sharing `looks_binary`/`detect_file` changes no measured path.
Unverified: GUI timings and atlas memory (no Xvfb), native macOS.

## 2026-10-13 shared single-document Markdown (code-reader ticket 18)

Single-document parsing, source mapping, front matter, local-image validation/decoding and code-block syntax
moved to `lenz-content::markdown` (`parse` now refuses a source over `bytes_per_side` itself, as `parse_pair`
already did per side); callout/removed/highlight colours to `lenz-content::theme`; `ReadingStyle`, block
shaping and indentation to `lenz-gpui::markdown`. Lenz keeps pairing, source diffs, projection and Preview
state. `pulldown-cmark` was already built for the app (same version, now without default features in
`lenz-content`), so nothing new compiles. Full release suite, two candidate runs (`18-after`, `18-after-2`)
against `17-after`: the rows over +10% differ between the two runs (`blame/HEAD~100/first`, `image/4k-diff`,
`syntax/visible-spans` in the first; `tui/tabs/*`, `tui/images/decode-diff-4k`, `search_session` first batch in
the second), and each overlaps an earlier run's samples: `image/4k-diff` 35.8–42.4 ms vs 33.9–41.2 ms;
`blame/HEAD~100/first` 2.19–3.02 vs 2.35–3.73 ms; `tui/tabs/close-ready` is bimodal (~1 or ~7 ms, all ~7 at
`17-before`, mixed at `18-after-2`). No code on those paths changed: noise. Unverified: GUI timings (no Xvfb),
native macOS.

## 2026-10-14 find options and the shared matcher

Find, merge find and Find in Change Set moved from the hand-written case-insensitive matcher to
`lenz-content::find::Matcher` (`regex`, already linked through tree-sitter) for case / whole-word / regex
options. In-process find over 100k lines, release, interleaved with the base build (`bc8f5bf`):

| Experiment | Outcome |
|---|---|
| Every query through `Regex::find_iter`, one iterator chain (`Filter<Chain<Flatten…>>`) per line | **Rejected.** `search/find/needle` 4.8 → 8.4 ms, `e` 8.2 → 14.6, `absent` 3.9 → 2.4 (three alternating rounds agreed). The per-line call and the adapter chain dominated short lines with many matches. |
| ASCII literal queries on ASCII lines compared byte-wise (the old algorithm), in the same chain | **Rejected.** 6.2 / 6.0 / 11.3 ms: the chain (`Filter`/`Chain`/`Flatten` over `Option`s) was ~30% of the profile. |
| One concrete `Ranges` iterator (enum: ASCII bytes, expression, done) still holding `regex::Matches` | **Rejected.** 5.7 / 4.7 / 9.5 ms: the large `Matches` value made every line's iterator big. |
| Same iterator, expression searched with `find_at` from a stored offset | **Kept.** 4.9–5.0 / 3.9 / 8.4 ms vs base 4.8 / 3.9 / 8.2 (noise); regex `search/find-regex` 11.0 ms (new). A test pins the byte path to the expression's matches. |
| Literal queries compile their expression only for the first non-ASCII line (a Unicode case-insensitive expression takes about 1 ms to build) | **Kept** (no measurable effect on the suite's workloads, which are ASCII; saves the build per keystroke and per Change Set start). |

Full suite (`--profile full`, three runs) against the base: `search_session.complete_96k_lines` 3.6 → 4.9 ms
(+30%), reproduced in three interleaved rounds; the profile shows the background search's per-line matcher
(4.4% → 6.4% of samples). Accepted by the user as a deliberate tradeoff (4.9 ms absolute). Other rows over 20%
moved both ways and did not reproduce: `tui/pty/input-first-byte` +93% in the suite, but 0.49–0.64 ms new vs
0.54–0.82 base with the order alternated; `startup/*/load_ms` 3 → 4 ms is the 1 ms resolution;
`ui/merge/undo-keep-base` +33% beside `accept-theirs` −19%. Unverified: native macOS.

## 2026-10-15 sticky scroll: declarations from the highlight parse

Sticky scroll asks the background highlight parse for declarations (the tags query on the same tree) while it is on
(the default). Release build, same machine, against `main` (230393a):

| Experiment | Outcome |
|---|---|
| Tags query compiled lazily inside the parse's syntax arena | **Rejected.** The query's memory lived in the arena and tree-sitter aborted (`query.c` pattern map assertion) in the `syntax/*` workload; the query is now compiled before the arena, as `declarations_while` already did. |
| Declarations in the same parse (100k-line Rust, folds on) | **Kept.** `syntax/parse` 271–275 ms, `syntax/parse-declarations` 380–399 ms (three runs): about 110 ms more, off the UI thread, only while sticky scroll is on. Tags query compile on first use: Rust 14 ms, TypeScript 35 ms, Python 5 ms. |
| Sticky lookup per frame (11,112 declarations) | **Kept.** `syntax/sticky-lookup` 0.38–0.40 µs (binary search plus nesting depth). |

Full suite (`--profile full`, three runs) against the `main` run of 2026-10-14: rows over 15% moved both ways
(e.g. `ui/merge/keep-base/first-damage` −39%, `tui/merge/cancel-queued-200` +98% at 0.3 → 0.6 ms). The startup CPU
rows (`startup/warm/small/cpu_seconds` 0.54 → 0.75 s) did not reproduce with the order alternated (three rounds, three
runs each): small files 0.42–1.06 s on both; 100k-line Rust first paint 179–199 ms on both, background CPU median
2.28 → 2.43 s and RSS +1–2 MiB (the declarations). The background parse cost was accepted by the user as the
feature's tradeoff. Unverified: native macOS.


## 2026-10-17 shared Reader and Diff features

Shared appearance preferences, bounded in-document find behavior and the GPUI
find control retain separate application cores. The [verification report](shared-features-performance.md)
records source/executable identities, original and rebuilt baseline comparisons,
40 alternating timing pairs, private-display checks and 30-second find stress.
Timing intervals included zero; anonymous-memory changes were near zero against
the original binaries, while file-backed RSS varied between baseline sets.

The shared font-size probe initially reproduced Reader ignoring preferences, then
passed at 13/26/32. Review found clipped large-font context menus; viewport bounds,
selected-row scrolling and accumulated pixel-wheel movement passed red/green
adapter checks and native 800×600 inspection. A stale-Cargo-artifact benchmark
attempt was rejected and retained separately; forced workspace release rebuilds
and immutable executable copies corrected the experiment. Long stress, cold
starts, native macOS and physical display latency remain unverified.

## 2026-10-18 Reader TUI workspace integration

The existing reader terminal adapter now uses local workspace content and the
same core command catalog as the reader GUI. The [integration report](code/tui-performance.md)
records the full local gate, staged launcher PTY checks, raw identities and
separate GUI/TUI comparisons. Five alternating GUI startup pairs and three scroll
pairs showed comparable timing and process memory: large-text content marker
148.29 → 148.63 ms, scroll intervals 48.001 → 47.999 ms on lavapipe.

Against the standalone reader with its older content dependency, seven terminal
startup pairs measured first frame 2.87 → 3.20 ms and source content 6.55 → 6.76 ms.
The different shared-content versions prevent attributing that small early-frame
shift to the crate move alone. Sixty-second page-navigation runs both completed
740 cycles at about 0.50 ms median feedback; candidate post-stress RSS was
35.89 MiB versus 37.46 MiB. Neither short stress nor RSS proves leak freedom.

The first collector attempt rejected a corpus directory named `*.rs` while
hashing source identity. Its failed log was retained; hashing only files passed
a red/green regression test and the complete collector suite. Native macOS,
hardware rendering, installed providers, long sessions and release packaging
remain unverified by this integration.


## 2026-10-18 Reader navigation and provider recovery checks

The reader TUI now shares GUI navigation and contextual commands; both readers expose language-server
status and recovery. The [reader verification record](code/tui-performance.md#2026-10-18-menu-parity-and-lsp-recovery)
retains focused release comparisons and their limits. Source-content feedback, sustained input, GUI scrolling
and memory were comparable in these short checks. An apparent small-source GUI startup increase did not
repeat across nine further alternating pairs. Moving the terminal brand into the footer confounded the old
first-brand endpoint; a controlled repeat measured the shared tab label and source content instead. No
performance tradeoff was accepted. Native displays, macOS and long sessions remain unverified.


## 2026-10-18 in-app Java runtime repair

Java runtime discovery, validation and settings writes use the existing core workers on demand. The
[reader verification record](code/tui-performance.md#2026-10-18-in-app-java-runtime-repair) retains the full
local gate, identical GUI/TUI settings replay, staged-launcher Java 21 → Java 26 repair, source preservation,
and production executable comparisons. Runtime selection does not install software or infer compatibility
with every JDT LS version. Short private-display/PTY checks do not cover long sessions or native macOS/Windows.

The first GUI feedback collector expected F2 to dismiss its own modal; it correctly received no paint. The
collector was corrected to send Escape. A subsequent comparison included a cold shader-cache launch; that
run is retained separately and a warmup pair precedes the final seven alternating pairs. No performance
tradeoff was accepted.


## 2026-10-18 per-directory Reader workspaces

The shared core restores tabs and reading positions from the existing per-project places store. Checkpoints
happen on directory switches, normal window/view closure and application quit; the existing saver performs
writes, and inactive tabs remain metadata until activated. The [verification record](code/tui-performance.md#2026-10-18-per-directory-workspaces)
retains the local gate, core/adapter checks, TUI → GUI → TUI replay, native private-display close/reopen and
staged-launcher checks with fifty saved tabs. Source files remain unchanged.

The round-trip test caught stale GUI state when relying solely on entity destruction. Explicit close/quit
checkpoints and an awaited background quit flush fixed it. A first inline workspace representation enlarged
the completion enum; boxing that optional metadata kept the normal completion path compact. No new idle
worker was added. Forced termination, long sessions and native macOS/Windows remain unverified.

## 2026-10-18 Reader GUI app menu

Reader reuses its shared command catalog for a grouped ☰ app menu and the Diff-style Commands footer control;
TUI command labels expose the same groups. No new service, dependency or document copying was added. The full
local gate and actual input parity checks pass. Private production screenshots cover dark, light and narrow
layouts. See the [verification record](code/tui-performance.md#2026-10-18-code-gui-app-menu-and-commands-control)
for raw evidence, configuration, limitations and timings.

Seven alternating production GUI pairs measured first feedback 172.60→173.50 ms and Commands response
24.79→26.06 ms; four additional pairs measured 166.96→172.54 ms and 24.21→23.03 ms. Response differences reverse
and startup samples overlap. GUI RSS is about 0.7–0.9 MiB higher across these runs; the detailed repeat locates
most of the difference in file-backed pages (97.32→97.91 MiB), with anonymous RSS 53.62→53.56 MiB. Exact RSS
preservation is not established; mapped-file attribution remains unverified. The new app-menu stress has flat
RSS for 19 open/View/back cycles over 15.24 seconds. Terminal content, input and RSS remain close to baseline.
These are short software-rendered Linux checks, not native macOS/Windows or long-session/GPU-memory proof.


## 2026-10-18 Reader Search Everywhere

Files, local syntactic symbols and actions now share bounded core ranking and one tabbed popup in each adapter.
Shared snapshots and existing cancellable workers avoid loading candidate documents, starting language servers
or adding idle services. Revision checks reject stale clicks; live action availability is validated centrally.
The [verification record](code/tui-performance.md#2026-10-18-reader-search-everywhere) retains the full local gate,
actual adapter input replay, native private-display double Shift, enhanced-terminal reports, production captures,
raw timing/memory samples and source/executable identities.

A focused review found deleted symbols surviving when no indexing job remained; declaration invalidation and
completed rescans now refresh the popup, with a red/green sole-source-deletion regression. An initial native
GUI OCR check missed visible category labels; cropped/upscaled recognition corrected the collector, with no
application change. Temporary event traces were removed and the diagnostic debug executable rebuilt clean.

Seven alternating GUI pairs measured first captured image 180.75→175.32 ms, F10 response 25.38→24.93 ms and
RSS 175.83→175.95 MiB; ten terminal pairs measured content 7.51→7.18 ms, arrow feedback 0.487→0.479 ms and
RSS 13.42→13.52 MiB. These normal-reading samples show no reproducible slowdown. The 100,000-file rank-only
probe costs 4.02 ms; the new Files rank plus row metadata costs 4.38 ms, and All plus 10,000 declarations costs
4.57 ms. These worker outputs differ, so they do not establish an adapter-latency regression. New-popup stress
runs last about fifteen seconds in each adapter; their RSS ranges are bounded for the observed interval, not
leak proof. Native macOS/Windows, physical display latency and long sessions remain unverified.


## 2026-10-18 LSP version context and runtime repair

Mise's selected Node installation lacked Pyright, while Reader showed only stderr's generic final hint.
Bounded raw head/tail capture now retains the cause and recovery hint, with resolved executable and failure-only
runtime/version evidence. The existing Java chooser now also repairs Pyright by selecting an already-installed
Node runtime, without installing tools or changing global mise settings. The [verification record](code/tui-performance.md#2026-10-18-lsp-version-diagnostics-and-runtime-repair)
retains red/green diagnostics, the full gate, final core/clippy checks, GUI/TUI settings replay, actual production
repair and version display, private dark/light/narrow captures, and an initialize/shutdown handshake for the
reported workspace. Provider settings preserve custom launch options, unknown JSON and disabled states.

Version checks now have bounded output and a three-second deadline; no periodic probe or idle worker was
added. Runtime discovery and validation are requested explicitly, and error probes happen after failure.
The first seven GUI pairs and a four-pair repeat showed approximately five milliseconds more startup time;
twenty additional startup-only alternating pairs measured 174.64→173.47 ms, so the difference did not reproduce.
F10 response differences reverse across runs. Terminal content/input remain comparable. GUI file-backed RSS
is about 0.57 MiB higher in the twenty-pair repeat, while anonymous/shared memory is comparable; exact RSS
preservation and mapping attribution are unverified. Chooser stress has a bounded sampled range in both
adapters, with terminal RSS flat for the final twenty of 120 cycles and GUI RSS stable over fifteen cycles.

A fixture script rewrite/execute race was corrected with atomic publication of fresh script inodes; no
production retry was added. Initial PTY harness failures (duplicate TERM and tightly sequenced Escape/F2) are
recorded and excluded from measurements. Native macOS/Windows, hardware latency, full project analysis and
long-session leak behavior remain unverified. Runtime probes may delay a failure report by up to three seconds.


## 2026-10-18 Reader popup scrolling, caret arrows and Recent Files

Popup wheel input now changes only the viewport, plain source arrows move the shared caret, and Ctrl+E reuses
file-search rows with icons, paths and fuzzy matching. Recent ranking stays bounded to saved MRU entries and
is immediate to preserve Ctrl+E, Enter; project name searches retain their cancellable worker. No dependency,
idle service or full-document copy was added. The [verification record](code/tui-performance.md#2026-10-18-reader-popup-scrolling-caret-arrows-and-recent-files)
retains the full local gate, red/green regressions, combined GUI/TUI input replay, normal releases, private
production dark/light/narrow checks, terminal restoration, raw samples and source/executable identities.

Review caught source-byte row lengths being used for expanded tabs/inlay hints during unwrapped cursor
movement, and a dismissed Places popup reusing its old viewport. Focused regressions cover both fixes. Native
collectors initially confused OCR/background tab text and persistent clipboard notices; semantic Enter/copy
assertions and popup-only checks corrected those assumptions. Failed evidence remains separate.

Seven alternating GUI pairs measured first image 178.42→175.96 ms, F10 feedback 25.00→25.34 ms and RSS
175.82→175.91 MiB. Ten terminal pairs measured first source 7.64→7.76 ms and RSS 13.63→13.68 MiB. Down feedback
was 0.502→0.415 ms, with the requested semantic change from scrolling to caret movement. These samples remain
close to baseline; exact preservation is not proven. New Recent stress lasted 15.35 seconds/34 cycles in GUI
and 15.02 seconds/73 cycles in terminal, with RSS ranges 182.73–182.88 MiB and 9.742–9.797 MiB respectively.
These short bounded samples are not leak proof. Native macOS/Windows, GPU memory and hardware display latency
remain unverified.

## 2026-10-21 Reader trackpad input and LSP indexing progress

Quarter-row trackpad events were rounded to zero, while Ruby LSP's reported percentages were discarded.
Accumulating movement per pane/document and retaining structured work-done reports fixes those reproduced
client defects. Tests also caught fractional overscroll delaying reversal at EOF/right and preview-tab ID
reuse carrying movement into another document. Both footers expose progress; no server coverage was reduced.
The complete local gate and the real Ruby LSP 0.26.11 fixture pass.

The [verification record](code/performance.md#trackpad-scrolling-and-indexing-progress-2026-10-21) retains
raw identities and the limits of the measurements. Final alternating GUI first content measured
126.78→126.65 ms; the software-rendered scroll probe remained near 48 ms with text and a loading Ruby
project. Fifteen-second text scrolling used 7.51→7.52 seconds of reader CPU and settled at 166.04→165.15 MiB.
An intermediate +4 MiB RSS difference did not reproduce with the final executable or idle-memory attribution.

An initial Ruby fixture lost the installed user gems through XDG isolation; explicit GEM_PATH and a
server-presence assertion corrected it. Early semantic/terminal artifacts with uncertain provenance were
excluded and rebuilt from the unchanged source. These checks do not prove faster server indexing or native
macOS responsiveness. The reported Rails app, native platforms, long sessions and GPU memory remain unverified.

## 2026-10-21 shared GUI wheel handling

Wheel conversion, Shift redirection, fractional steps and overscroll discard now live in `lenz-gpui::scroll`.
Reader and Diff share the input arithmetic while their existing cores retain document state. Diff's source
view already kept fractional positions, but discarded small vertical movement on diagonal events; a
red/green regression now exercises both sides in all four modes. Its PR description and Reader use the
same step/clamp helpers. A repaint regression also caught Reader clipping the last partial column; one
ceiling in columns now governs input and render limits. No dependency or background worker was added.

The [verification record](code/performance.md#shared-gui-wheel-input-2026-10-21) retains the full local gate,
actual adapter checks, repeated production timing, RSS attribution and ten-second scroll stress. Final
wheel feedback measured Diff 27.04→27.23 ms and Reader 25.53→26.11 ms; the earlier repeat moved in the other
direction. An earlier 2.8 MiB Reader RSS difference reduced to 0.46 MiB in the final repeat, predominantly
file-backed pages; exact preservation remains unproven. A failed private-display connection attempt was
excluded and repeated with one owned display for the batch. Native macOS/Windows, physical trackpad and
display latency, long sessions and GPU memory remain unverified.

## 2026-10-21 large Rails initial indexing

A pinned Discourse 3.5.0 checkout (8,294 Ruby files, 277 installed bundle gems) reproduced substantial
one-time indexing with Ruby LSP 0.26.11. The [experiment record](code/performance.md#large-rails-indexing-experiment-2026-10-21)
retains exact exclusions, phase measurements, raw samples, executable/source identity and limits.
Without Ruby timing hooks, selected project and tooling-gem exclusions reduced readiness from 13.20 to
10.67 seconds (19.2%) and peak summed driver/server RSS from 747.8 to 648.0 MiB, across three samples per case.
Every sample completed the full local declaration index and a real cross-file definition check.

Dependency parsing dominated; disabling linting does not remove RuboCop/Parser source from navigation
indexing. Pausing Lenz's crawl had a modest server gain but delayed local symbols from 8.60 to 22.04 seconds
and increased peak RSS in the instrumented matrix, so it was rejected. Disabling automatic decorations was
inconclusive; YJIT did not improve startup in the uninstrumented confirmation (13.45 seconds).
An initial recursive-glob check corrected `/**` to `/**/*.rb` before exclusion measurements. Ruby timing
hooks inflated the apparent gain, which is why the final claim uses the confirmation without those hooks.

Exclusions remain opt-in because they remove navigation coverage; no runtime defaults or user settings
changed. These are short Linux shared-core/provider runs, not frontend latency or sustained stress.
Native macOS, the reported private Rails project and Rails add-on boot remain unverified.

## 2026-10-21 practices from other LSP editors

[Primary-source research](research/large-workspace-lsp.md) found explicit tooling-gem exclusions, scoped
configuration, correct roots and server reuse in other editors. The narrower [follow-up trial](code/performance.md#editor-lsp-practices-trial-2026-10-21)
kept Discourse’s default project-file coverage while excluding eleven tooling gems: Ruby LSP readiness measured
13.33→11.94 seconds (10.4%), peak summed core/server RSS 724.5→682.8 MiB, across three fresh sessions per case.
All samples completed the full local index and navigated into both an application concern and ActiveRecord.

A 30.082-second, 1,062-switch run retained one Ruby LSP process and returned nonempty file symbols after
every switch (median 28.86 ms). Lenz already implements this reuse; no new orchestration was added. A
preflight dependency check needed to wait for the actual asynchronously opened target, rather than only
request/loading state. The measured driver does so. Project-scoped initialization settings remain a useful
gap; global exclusions would also affect unrelated projects. Watcher exclusions and server-owned caches
cannot be assumed to reduce Ruby LSP's first index. Tooling exclusions remain opt-in, and source navigation
into those gems is lost. Native macOS, the private app, Rails add-on boot and long sessions remain unverified.

## 2026-10-21 project-scoped language-server tuning

Per-workspace initialization/configuration settings now live in user-owned provider configuration, with
shared F2/menu actions for the measured Ruby tooling-gem profile and complete project reset. Only the
saved provider/root restarts; atomic writes preserve unrelated settings, failures leave servers intact,
and held-completion tests cover switching projects and cancelling an in-flight symbol search. Actual
GUI/TUI input replay covers both appearances and tiny layouts; the full local gate passed.

The [verification record](code/performance.md#project-scoped-lsp-settings-2026-10-21) retains all twelve
standalone release Rails samples: default readiness 13.86→13.78 seconds; the new binary's
scoped tooling profile 12.92 seconds (6.2% below its defaults), with peak summed RSS
761.3→673.6 MiB. Every sample completed the full local declaration index and application/Rails-gem
navigation assertions. A 30.043-second, 1,020-switch run retained one Ruby LSP process.

An initial combined Cargo build enabled GUI test dependencies and unified GUI image features into the
core example, making its release workload incomparable. Executable sizes exposed the issue. Those
measurements and investigation repeats are retained as diagnostics; production GUI, standalone core and
terminal builds were separated and all accepted workloads repeated. Review also caught a cancelled Symbols
request retaining its spinner; a red/green regression now finishes the result with a retry message.

Saved GUI binaries initially measured first image 156.81→163.63 ms, and a repeat retained that startup
difference. A fresh build of the exact pre-change source snapshot did not reproduce it: six alternating
pairs measured first image 165.06→162.13 ms and wheel feedback 26.15→25.12 ms. Both source identities and
comparisons are retained; preservation against the older executable remains unproven. No deliberate startup
tradeoff was accepted. Terminal source receipt measured 6.50→6.62 ms. Ten-second GUI and five-second terminal stress retain durations and RSS
ranges in the record. No default coverage was reduced; opting in loses navigation into the excluded
tooling gems. Native macOS/Windows, Rails add-on boot, the private app, GPU memory and long sessions remain
unverified; short Linux timing/RSS samples do not establish exact preservation or leak freedom.

## 2026-10-21 persistent declaration and Ruby gem cache prototypes

The [experiment record](code/performance.md#persistent-index-prototypes-2026-10-21) compares two isolated
prototypes on the pinned large Discourse fixture. Saving the existing local declaration records and validating
every source file reduced full local coverage from 7.364 to 0.168 seconds in the component probe. In five
real Session pairs, local completion improved 7.895→0.488 seconds, Ruby LSP Ready 14.451→13.550 seconds,
and sampled CPU use 22.67→13.95 CPU-seconds, with all local candidates and application/Rails-gem navigation
checks preserved. This selects content-validated local persistence as the next implementation direction;
no production cache or server-startup policy was added.

The single-root prototype's driver peak fell about 273→43 MiB, while combined startup peak RSS increased
732.6→759.3 MiB due to Ruby LSP's measured residency. The two 30-second stress trials did not retain the same
combined-peak increase; overall memory preservation remains unproven. Cold creation has one sample only.
Production lifecycle, schema/digest validation, bounded storage, cancellation and adapter checks remain work;
no performance tradeoff has been accepted.

Metadata-only validation saved about 31 ms but returned stale names after an equal-size, preserved-mtime edit,
so it was rejected. Parser-gem record replay reduced instrumented server readiness 15.30→14.43 seconds,
but an application reopening Parser::Base produced duplicate singleton-class records after replay. The simple
replay design is rejected; dependency records need current-project ownership/resolution. Initial harness
failures involved normalizing lazy empty mixin lists and reusing a mutation fixture; corrected checks retain
the actual prototype counterexamples. Native platforms, frontend display/scrolling, Rails add-on boot,
the private app and long sessions remain unverified. Raw sources, identities, samples and check logs remain
under `target/perf/index-cache-prototypes/`; both production adapters and runtime sources were preserved.


### 2026-10-21 branch switching and cache identity follow-up

The [follow-up record](code/performance.md#branch-switch-follow-up-2026-10-21) exercises an actual disposable
A → B → A checkout. All local-index results match fresh extraction, but returning to identical A source
still reparses 3/4 files because the prototype requires inode/mtime equality. The next cache design should
reuse by content plus parsing context, with bounded recent versions and a separate current inventory.
This improvement is proposed, not measured or implemented.

A cache-disabled shared-core probe also reproduces an existing stale-listing gap after synthetic watcher
overflow or a directory-only event: a rescan discovers paths but retains old records for surviving files.
Exact-file notifications repair the index. Fixing coarse/full invalidation and validating live checkout
races takes priority over changing cache formats or adding parallel hashing. No production code changed;
macOS notifications and live Rails/LSP branch switching remain unverified. Evidence is retained under
`target/perf/index-cache-followup/`.

## 2026-10-21 live checkout and watcher recovery

The shared core now repairs the stale declaration listings reproduced above: directory changes invalidate
descendants, overflow rebuilds known declarations, and completed scans reconcile added/deleted files with
Ruby LSP. Open searches rerank, obsolete work is rejected, and both adapters' actual keys/results are tested.
Registration validates missed changes without discarding unchanged records. No persistent cache was added.

The [verification record](code/performance.md#checkout-and-watcher-recovery-2026-10-21) exercises actual
Discourse A → B → A checkouts twice while suppressing precise OS events. The changed subtree recovers local
symbols in 0.104–0.109 seconds; simulated overflow takes 7.537–7.584 seconds for the full background rebuild.
Exact definition checks exposed Ruby LSP's deferred indexing of changed open documents. An internal
document-symbol refresh and a disk-state report after closing a dirty document repair that gap without
replacing navigation requests or restarting the server. The final live test and full local gate pass.

Four final default-coverage pairs measured local completion 7.262→7.377 seconds, Ruby LSP Ready
12.830→12.610 seconds and peak summed RSS 740.1→740.9 MiB. An earlier equivalent-settings comparison had
a larger Ruby RSS shift; identical-configuration repetition did not retain it. GUI first image/wheel feedback
measured 156.04→154.83 / 26.61→24.17 ms; TUI first source bytes 6.04→6.20 ms. The after binary completed
1,041 successful switch/symbol cycles in 30.036 seconds with one server. Exact preservation and leak freedom
are not established; detailed ranges and the larger after stress maximum remain in the report.

Rejected experiments include treating watch registration as a rewrite (local startup 8.204→9.430 seconds),
requeuing the currently running chunk during unchanged rescans, and accepting stale Cargo artifacts from
the prior prototype as a baseline. Separate clean source builds, registration handling and a queue regression
test resolve those issues. Fuzzy symbol matching was also an inadequate checkout oracle; exact definitions
exposed the real Ruby defect. Native macOS/Windows, GPU memory, Rails add-on boot and long sessions remain
unverified. Bundle/runtime changes may still need a manual server restart. Raw evidence is retained under
`target/perf/watch-invalidation/`; the bounded content-version cache remains the next separate experiment.

## 2026-10-21 configurable content reuse and index rebuild

The [implemented comparison](code/performance.md#configurable-index-reuse-and-rebuild-2026-10-21) now uses
bounded, content-validated declaration persistence in the shared core. Cache reuse and Ruby tooling exclusions
default on, both have GUI/TUI opt-outs, and **Rebuild Project Index** drops local saved/current declarations,
refreshes open documents and restarts the project's servers. Explicit Ruby overrides retain precedence.
Source bytes and settings survive rebuild; server-owned workspace/build caches remain server-managed.

Four alternating release rounds measured previous → both-enabled reopening local completion at
**8.122→0.523 seconds**, Ruby LSP Ready **14.046→11.611 seconds**, sampled CPU **22.84→12.41 CPU-s** and
peak summed RSS **726.6→682.0 MiB**. First uncached local completion stayed **8.054 seconds**, with Ruby Ready
at **12.070 seconds**. Cache-only mode retained a combined-memory cost: **750.8 MiB** initially and
**762.9 MiB** in a four-round investigation repeat, versus **727.7 MiB** for the repeated previous binary.
Most combined variation is in Ruby; warm driver residency also increases. The report preserves this tradeoff.

Actual A → B → A checkouts twice validate declarations and exact old/new definitions. Simulated event loss
recovers local coverage in **0.516–0.526 seconds**, with Ruby checks finishing by **5.557–5.831 seconds**.
Explicit drop/rebuild then takes **11.335 seconds**. A 30.020-second after run completes 1,038 successful
switch/symbol cycles with one server. Storage tests cover bad checksums, extractor changes, same-size edits,
recent versions, late writers, cancellation and bounds. The full local gate passes, including actual adapter
input in both appearances and narrow layouts.

Initial GUI and TUI startup differences prompted repeats. The six-pair GUI repeat and sixteen-pair isolated
TUI startup check did not retain them; twelve pinned TUI pairs also had essentially equal startup/CPU times.
Raw original/repeated results and short stress ranges remain in the report; exact preservation and leak
freedom are not claimed. A real pending-symbol spinner defect found during review was reproduced and fixed;
the initial interrupted timing collection is excluded from final claims. Native platforms, physical scrolling,
GPU memory, Rails add-on boot and long sessions remain unverified. Evidence is under `target/perf/index-settings/`.

## 2026-10-21 cross-language saved-index validation

The [cross-language record](code/performance.md#cross-language-index-validation-2026-10-21) validates the
unchanged implementation on all nine other declaration grammars. Three samples per setting on generated
1,200-file corpora measure complete local coverage at **164–347 ms with reuse off**, **174–360 ms for first
cache creation**, and **21–23 ms with saved declarations**: **7.6–15.7×** faster reopening. First creation adds
5–16 ms here; this cost and the synthetic nature of the workload are explicit. Short process samples do not
establish precise memory preservation.

Ten real-server scenarios pass: Rust, Python, Java, Kotlin, JavaScript, TypeScript, TSX, HTML, CSS and a second
TypeScript run through tsserver. Exact definitions, file symbols, A → B → A content changes with synthetic
overflow, rebuild, opt-out and unchanged source bytes are checked. Java/Kotlin answer the checked definition
while background indexing continues; semantic indexing speedups are unproven. Newer Rust/Java/VS Code server
versions retain the existing compatibility notices because this is focused coverage.

A normal core regression compares all declaration fields and syntax-error counts with fresh extraction,
including Unicode/CRLF, persisted reopen and same-size/preserved-mtime edits. The first test wrongly assumed
a compact Kotlin fixture would be warning-free; the corrected oracle preserves the extractor's warnings.
All large fixtures are warning-free. A probe build was corrected to use the public action catalog without
changing runtime APIs. The full local gate passes. No runtime behavior changed, new dependency was installed,
or user configuration was edited. Raw evidence is in `target/perf/index-languages/`; native macOS, full-server
completion, production dependency graphs, physical scrolling and long sessions remain unverified.

## 2026-10-21 further indexing experiments

The [three isolated prototypes](code/performance.md#further-indexing-experiments-2026-10-21) leave production
runtime and frontend executables unchanged. On Discourse, content-aware notifications reduce watcher-overflow
recovery through exact semantic checks from **5.503 to 0.809 seconds**. Three alternating rounds cover two
A → B → A cycles each, exact old/new definitions, no-op overflow, missing fingerprints and explicit rebuild.
Full hashing costs about 267 ms; even directory-scoped discovery/comparison costs 71 ms and regresses normal
directory recovery from **0.548 to 0.636 seconds**. The extra directory scan is rejected. Next integration
should reuse inventory/index reads, with background validation and conservative fallback; fingerprints must
also stay current after ordinary edits to avoid stale results on a later checkout back.

A borrowed-UTF-8 cache-hit path reduces isolated warm local indexing **250→237 ms** and sampled peak RSS
**44.6→38.2 MiB**. First cache creation is 29 ms slower; nine smaller language corpora show mixed shifts
around 22–23 ms. Defer this small gain. The candidate passes 340 core tests (16 existing ignored), all 12,077
Discourse candidates against fresh extraction, and encoding/offset/line-boundary checks. Fingerprint checks
cover preserved-mtime edits, rename and missing snapshots. Initial probe build errors were corrected in
isolated examples; their logs are retained.

A serial-client helper retains a whole headless Session and real Ruby server across new client processes.
Reopen medians improve **12.329→0.956 seconds**; disconnected checkouts, an injected reconnect edit,
lockfile/config changes, rebuild and expiry pass. Initial startup stays 12.6–12.8 seconds. A 29.906-second idle
interval holds **699.1 MiB** and uses **0.09 CPU-seconds**. Expiry at 35 seconds stops Ruby but leaves a
**66.8 MiB** helper until shutdown. This remains an opt-in design candidate, with simultaneous-view isolation,
full runtime identity, crash recovery and daemon security unproven.

Raw sources, binaries, identities, configs, 92 cache samples, nine recovery scenarios and both helper
scenarios are retained in `target/perf/index-next/`. Only README/report/notebook text changes in the normal
tree. The prior full application gate is not rerun; local links and whitespace are checked. Native macOS,
frontend integration, physical scrolling, GPU memory, multi-project limits and long sessions remain unverified.

## 2026-10-21 integrated content-aware overflow recovery

The [shared-core implementation](code/performance.md#content-aware-overflow-recovery-2026-10-21) retains the
digests already computed by saved declaration indexing and compares them through the existing background
reads after overflow. It adds no extra directory walk, read or content hash. Ordinary file/directory updates retain
their behavior; precise edits, registration during recovery, overlapping overflows, missing reads and index
limits have conservative handling. The existing saved-index opt-out disables filtering, and explicit rebuild
still clears records and restarts the project's servers. Both frontends use the same implementation.

Initial paired release results on Discourse improve overflow recovery through exact semantic checks
**5.560→1.137 seconds** (about **4.9×**), ordinary directory recovery **0.576→0.501 seconds**, and no-change
overflow **5.658→1.244 seconds**. Three further pairs confirm overflow **5.761→1.053 seconds**. Both sets
verify two A → B → A cycles, exact local/server names, old/new definitions, deletion, opt-out and rebuild.
Complete-scenario sampled CPU falls **83.67→69.06 CPU-s** initially and **87.72→75.06 CPU-s** in the repeat.
Pre-restart summed peak RSS falls in both sets. Full-scenario RSS rises initially (983.48→1,049.51 MiB),
then reverses in the repeat (1,066.57→1,043.61 MiB); the report preserves both. Per-file fingerprint storage
adds roughly 1–2 MiB to measured reader residency within the existing accounted index bound.

Cold startup is not improved. Initial Ruby Ready timings rise 11.318→11.598 seconds cold and
11.043→11.189 seconds warm; four more pairs give 11.417→11.558 cold and 11.034→10.932 warm. Separate opt-out
startup improves local coverage 7.638→7.560 seconds while Ruby Ready rises 11.360→11.575. Rebuild and
post-opt-out timings in the longer sequence also prompted investigation. A real protocol trace proves the
same initialization, request counts and one identical 16,405-path opt-out notification; the delay mainly
precedes the final symbol query. The shared development host has unrelated active work, so small timing/RSS
differences are not attributed confidently to the change. All unfavorable samples and traces are retained.

Two final pairs on fixed CPUs retain the overflow gain (**6.930→1.404 seconds**) with ordinary directory
recovery **0.680→0.592 seconds**. Opt-out times are 8.783 / 10.950 seconds before and 10.157 / 10.339 after;
the second pair reverses the previous difference. Baseline variation contains both candidate times. This
does not establish a consistent opt-out regression, or prove exact preservation on an exclusive host.
Fixed-affinity full-scenario RSS is 1,072.11→1,069.47 MiB. The robust benefit is avoiding redundant overflow
work; native-machine startup and long-session resource behavior still need validation.

A deterministic completion-order test caught duplicate notifications when registration caused a follow-up
scan; preserving the baseline through that final inventory fixed it. Another test's initial candidate count
forgot Gemfile; the assertion was corrected. Exact-file events now remove their own pending entry directly,
without scanning the whole fingerprint map. The complete local gate passes. One existing GUI navigation test
timed out in an earlier gate, then passed alone and in the full rerun without a code change; its cause remains
unconfirmed. GUI/TUI input, startup and short stress checks pass; 30-second real-Ruby switch/symbol loops
retain one Ready server and complete 1,059 / 1,086 cycles.

Raw evidence, final production binaries, before/after source identities, configs, failed runs, protocol logs
and collectors are under `target/perf/overflow-content/`. Native macOS/Windows, physical scrolling, GPU memory,
long sessions and real-server speed in other languages remain unverified. The lighter UTF-8 cache path and
retained-server helper remain deferred.

## 2026-10-21 Language Servers menu refinement

Moved the diagnostic paragraphs behind one shared **Server Details…** action and reused each adapter's
scrollable snapshot popup with fixed Copy/Close controls. F2 and the application menu use the same compact
management actions; the full report remains available through Find Action. The [validation report](code/performance.md#language-servers-menu-and-details-popup-2026-10-21)
records the local gate, input/render parity, screenshots and paired release measurements. Initial GUI menu
feedback was a few milliseconds slower, but four repeated pairs reversed the difference; there is no
consistent menu regression in these samples. Other startup/input/RSS measurements are similar. Raw evidence
is in `target/perf/server-menu/`. Native macOS, GPU memory and long sessions remain unverified.

## 2026-10-21 Markdown control in the file header

Moved Preview/Source into each Markdown pane's header in both adapters, retaining the shared toggle and
keyboard/menu access in narrow panes. [Validation](code/performance.md#markdown-file-header-control-2026-10-21)
covers actual input, split-pane isolation, labels, themes, tiny layouts and paired release workloads.
Initial wheel feedback was slower; a second four-pair set reversed the difference, while ten-second scroll
throughput is nearly identical. Startup and sampled memory are similar. Raw evidence is under
`target/perf/markdown-control/`; native macOS, GPU memory and long sessions remain unverified.


## 2026-10-21 Lazy library browsing

Dependency definitions now reveal a shared Libraries tree. Directory reads are lazy, bounded and cancelled on
collapse, with request identities rejecting late results; sibling navigation keeps the existing project and
its declaration inventory. The [validation report](code/performance.md#dependency-libraries-in-the-explorer--2026-10-21)
covers the complete gate, actual GUI/TUI input and render parity, live Ruby LSP, virtual-source reopening,
limits and release comparisons. A 1,000-file library revealed in 0.811 ms in the core, while its unopened
10,000-file subtree stayed unread. The ten-second loop completed 21,907 collapse/expand cycles.

An intermediate build added about 3.8 MiB of mapped executable pages in GUI samples; smaps showed steady heap
use. Marking infrequent library mutations cold returned sampled RSS to the baseline range in repeated runs;
the final ordinary comparison measured 168.78→168.88 MiB. Extracting tree activation from the shared command
dispatcher into a cold function reduced an intermediate TUI executable-page increase. Final GUI startup was
13.18 ms slower, with a CPU-affinity control reducing the difference to 5.16 ms; earlier runs changed sign.
Capture/scheduling variability leaves the startup effect inconclusive. TUI RSS varied between samples,
including while syntax work was still running. Four final stress pairs measured 15.82→16.24 MiB median
terminal RSS, with nearly all the remaining increase in mapped executable pages and anonymous mappings
6.094→6.098 MiB. The cold extraction reduced but did not eliminate that increase. Failed collectors and all raw
samples remain in `target/perf/library-tree/`. Native macOS/Windows, GPU memory and long sessions are unverified;
virtual sources can only list visited files, and unfamiliar package layouts fall back to a nearby manifest or
containing folder. This work does not speed up a language server's own indexing.

## 2026-10-23 Reader snapshot migration

The core now owns indexed immutable current snapshots and a bounded view facade, with explicit
compatibility Document paths retained for the adapter/analysis migrations. The [measurement report](research/code-snapshot-migration-performance.md)
records source/executable identities, raw evidence, the full local gate and the measured performance decision.
Editing remains disabled at this stage.

Sharing original text removed a duplicate allocation; reusing decoded line-index ranges later removed
roughly 300 KB of copied offsets and 231 allocations for the larger fixture. Per-dispatch registry scans
were removed, cache accounting moved to ownership transitions, and prefix/storage accounting was fused.
The smaller exact-size/prefix cleanup passed stress but did not resolve opening latency. Earlier
shared-target samples are excluded after a real build collision; a concurrent-validation timing batch
is also excluded. All failed, intermediate and inconclusive samples remain retained.

Two clean final pairs still measure 6–8 µs extra core first-text time for 50,400 bytes and 24–88 µs for
945,000 bytes. Tail direction varies; this is not a preservation claim. The user explicitly accepted the documented opening and typical cached-operation costs on 2026-10-23. The final
180.15-second core stress passed with settled VmRSS 17.02→17.23 MiB, against baseline 17.93→17.96 MiB;
these are short-run process-memory observations, not leak proof. Ten alternating cached-operation pairs reproduced roughly 14 ms tails
in both baseline and candidate; their exact cause remains untraced. Typical cached-operation medians
rose by about 0.2 µs while p95 improved. The full local gate passed at `39a830c`, including actual adapters,
collectors and release checks. Native macOS, physical display latency, complete rendering/input migration
and long-session behavior remain unverified by this prerequisite.

## 2026-10-23 GUI snapshot windows

The [scoped GUI report](research/code-snapshot-gui.md) records the migration from
whole-line compatibility reads to current snapshots, shared resumable layout and
bounded native fragments. Paint, hit-testing, decorations and documentation anchors
share the same native origins. The 32-case focused adapter batch passes; the complete
08–10 integration gate remains pending.

A 50,000-mark source exposed966 retained window references after display suppression.
Omitting empty pieces/windows and coalescing hidden source intervals fixed retention
without losing the caret boundary or original copy bytes. The first long-emoji oracle
was invalid because an unbounded native prefix accumulated `f32` rounding; a painted
literal/glyph-width comparison now verifies exact selection. A combined constructor
check also caught and fixed the skipped failed-SVG source fallback. An early command
without the GUI test feature ran no adapter tests and is excluded from evidence.

A sequential release pair suggested 1–2 ms slower GUI startup, but eight alternating
pairs measured 142.45→142.39 ms and did not reproduce it. Ten-tab settled RSS measured
172.50→172.03 MiB; both 15-second scroll runs produced 314 frames and matching 48 ms
intervals on the owned Xvfb/Mesa display. No GUI performance exception is taken.
Raw samples and exact executables remain under `target/perf/editor-implementation/08/`.
The optional native-width diagnostic is version 1 and is excluded from production.
Its sampled default font did not reproduce the proposed positive-column/zero-advance
pair; TestPlatform glyph metrics differ from native ones. Native macOS, physical
presentation, GPU memory, arbitrary fonts and long sessions remain unverified.

A later owned native GUI/PTY probe found a shared Go To reveal gap: the correct
Unicode source byte is selected and copied, but its native glyph position is not
scrolled into view. Shared source-byte goals with identity-validated native feedback
fixed it; a narrow 600×300 replay with 100 trailing spaces paints and copies `END`
with unchanged source bytes. The identical final oracle rejects the old executable.
Full-window OCR initially missed visible text beside emoji; version 4 uses a normalized
source-band crop and was checked against both positive and negative screenshots.
Raw evidence is under `08/native-goto-oracle-v4/` and `08/native-goto-old-oracle-v4/`.
The final focused GUI batch passes 44 tests, and strict GUI Clippy passes. The complete
08–10 gate remains pending.

## Snapshot rendering/analysis integration — 2026-10-24

Tickets08–10 completed a phased local gate with focused repairs for Unicode/tab/hint
vertical movement and adapter fixtures. The unconstrained linker run was cancelled
before tests began because of I/O pressure; four-job resumption retained compiled
caches. No new stress or optimization loop followed. The user accepted the recorded
syntax-readiness, stress-memory and TUI startup/GoTo costs. Successful, unsuccessful
and inconclusive experiments, exact sources and raw evidence are linked from the
[batch report](research/code-snapshot-batch-08-10.md). Measurements precede the final
narrow caret repair. Native macOS and physical-display/GPU claims remain unverified.
Full validation and stress will run once after each batch of several tickets.


## Reader drafts, Save and captured queries — batch 11/12/13/16/18 (2026-10-24)

The [detailed performance report](research/code-editor-batch-11-18-performance.md) compares exact
`bb162738`/`bb2f55f4` release binaries. Correctness is recorded separately in the
[batch report](research/code-editor-batch-11-18.md). **The user accepted this batch’s documented costs on 2026-10-24; later costs require their own decision.**

| Approach or experiment | Outcome and evidence | Limit or next step |
|---|---|---|
| Snapshot-only current ownership, exact-read Save provenance and captured query continuations | Required behavior is implemented. Core first text adds 35/405 µs at 50,400/945,000 bytes; TUI content 7.900→12.075ms, cached switches 5.020→6.362µs. Load provenance adds raw hashing/ending and identity work; exclusive attribution is unproven. | Do not infer preservation from unchanged syntax readiness or GUI cadence. |
| Mixed three-minute core campaign | Candidate passes guards but completes 992,200 iterations versus 1,239,150 in the passing baseline repeat, with settled/peak RSS 20.39/34.61→22.07/36.31MiB. | Throughput reduction and CPU cost remain part of the pending decision. |
| Original baseline memory-trend failure | Retained: 18.86→21.24MiB and late close-together samples all above earlier maximum. Only that failed workload was repeated; the repeat passes unchanged assertions with similar throughput. | Neither allocator retention nor a leak is proved; no threshold relaxation. |
| Treat single-line native probe as scrolling | Rejected. Logical-end handling issues `Scroll(0)`; retained intervals describe repaint. Workload-v2 uses 2,000 lines and 30 distinct source crops per mode/build. Actual native intervals remain near 48 ms on the software display. | Physical frame pacing and CPU headroom remain unverified. |
| Average TUI residency bands into one preservation claim | Rejected. Original settled 37.73→46.42MiB; short zero-stress replays retain candidate 37.59 and 46.10–46.41MiB bands. Phase rows put most of the difference in anonymous residency after Find/reload. | Live owners versus allocator residency remains a follow-up; do not label RSS a leak. |
| Infer frontend editing performance from new command timings | Rejected. Candidate-only Session harness records 200 edits (median 15.65 µs), Undo/Redo 25.36/24.36 µs and one 0.807 ms Save, with exact disk/history/weak-release assertions. | Production typing/IME remains gated; one tmpfs Save is not storage-throughput evidence. |
| Initial auxiliary harness/parser errors | Preserved and corrected: one missing Arc conversion blocked compilation; an empty kernel-status field suppressed first diagnostic phase rows. Canonical PTY checks and the corrected parser self-check pass. | No passed stress was repeated for either correction. |

Timing ended before documentation work and other builds resumed. All sources, executables, commands, durations,
raw samples and failed attempts remain under `target/perf/editor-implementation/merge-11-18/performance/`.
Native macOS/Windows, physical presentation, GPU allocations, real providers and long sessions remain unverified.


## Existing-file editor foundation — batch 14–23 (2026-10-24)

The [batch report](research/code-editor-foundation-batch-14-23.md) compares accepted baseline
bb2f55f4 with private activation candidate fce466f. The full correctness gate is complete in phases,
including the real Ctrl-Q documentation regression repair. Native X11 default input/WM_DELETE and
ordinary Linux TUI input/Save/dirty-close checks pass. Mac/Wayland GUI remain gated.

One quiet campaign used prebuilt artifacts and identical fixtures. Startup/navigation and existing
three-minute core-stress throughput remain similar. One 180-second growing-history edit workload per
build, followed by complete independent Undo/Redo, passed: candidate cycles fell 5.8%, and every
matched cycle window showed higher edit medians (+0.048–0.319 ms). Eight TUI launches show +0.676 MiB
median startup RSS. The user explicitly accepted these costs on 2026-10-24 and activation merged; no optimization is claimed.

Editing and GUI RSS changes are mixed and allocator/history dependent. Lower peak editing RSS and
lower terminal post-workflow RSS do not establish an efficiency improvement. Candidate-only preedit
callback medians are 0.128/0.140 ms at 50 KiB/1 MiB, with four tagged warmups excluded from 32 samples;
these are synchronous callback wall times, not worker, paint or native display latency. Deferred
profiling is in the backlog; no extra stress was run. Raw samples, failed gate attempts, configuration
and hashes remain under target/perf/editor-implementation/merge-14-23/performance/.

## Integrated editor Linux review and campaign — 2026-10-27

The [Linux release report](research/code-integrated-editor-linux-validation.md) compares accepted
foundation `fce466f` with final Reader runtime `ff217fc` (fixture-only follow-up `d6fd35b`), and retains
canonical Diff/core/TUI measurements from `b072d0e`, whose production subtrees are unchanged by the
later Reader-only optimization. Native macOS tickets 03/24 and full acceptance ticket 68 remain open.
The report records the pending end-of-epic cost decision; passing correctness is not that decision.

| Approach or experiment | Result | Interpretation or limit |
|---|---|---|
| Weak diagnostic source identities and ordered publications; root/repository request epochs | Deterministic stale-identity/publication regressions fail before repair and pass afterwards. Template parity targeted repeats and the full gate pass. | Do not attribute every old timeout to these repairs. |
| Atomic recovery discard/new-Save coalescing and synchronous watch registration before background inventory | Reproduced ordering and watch gaps are repaired. Save As/recovery fixtures wait for real worker/startup barriers; each passes 128 repeated checks, and actual TUI rename passes 128 at concurrency eight. | No timeout increase; preserve exact pending-write, recovery and disk assertions. |
| Release marker baselines/HEAD blobs with inactive documents | Weak ownership and forced large-buffer GUI/TUI eviction assertions pass. | Cache accounting alone had missed ownership outside the cache. |
| Skip saved-marker materialization only for exact source metadata identity, and skip line-diff work for equal text | Valid red test observed one conversion instead of zero; final 15 marker tests and fresh full gate pass. Final 180-second Reader PTY RSS is 40.00/50.10 MiB settled/peak, versus baseline 45.70/51.00 MiB. | Initial candidate was 83.25/91.23 MiB; short before/after probes retain its residency band. No trimming or history cap was added. |
| Treat post-Reload baseline publication as idle | Rejected: the first candidate emitted one 139-byte marker update after the old readiness boundary. A delayed-output PTY fixture reproduces it. Schema 4 reports settling separately and repeats both executables. | Candidate preparation is 1.293 seconds/25 bytes; subsequent strict half-second idle is zero bytes/CPU. Do not relabel preparation as idle. |
| Final-owner server teardown with serialized child/stop handoff | Active/stopping-child regressions and real JDTLS checks pass without observer cleanup of its server. | Two Gradle cases leave a separately identified Gradle daemon; fixture cleanup is retained. |
| Ruby changed-draft completion immediately after didChange | Upstream reader/worker ordering reproduced with wire diagnostics. Waiting for changed-snapshot diagnostics repairs the fixture; five serial real replays pass. | No production workaround or enlarged deadline. |
| Demand only an already-running Ruff cancellation notice | Rejected: cancellation can safely occur before launch. Assertion accepts exactly both guarded outcomes; strict release Clippy and five actual provider replays pass. | Only test assertion/comment changed after the full runtime gate. Original failure is retained. |
| Accept a single higher GUI editing RSS sample as a leak or dismiss it as allocator noise | Neither conclusion is supported. Exact-byte production GUI editing passes; alternating source/executable pairs investigate the measured cost. | Allocation ownership and long-session leak behavior are not established by RSS. |
| Compare full-history verification totals after different cycle counts | Rejected as a matched timing claim. Candidate completed 13,176 versus 12,727 cycles; common-cycle byte counts and five timing windows are compared. | Full retained history/oracle intentionally grows. Peak RSS rose 94.73→111.89 MiB even though pre-Undo RSS was lower. |
| Treat test process wall time/child samples as production completion latency | Rejected. Real provider fixtures retain setup/network/observer work and coarse descendant discovery. | Short children may be unobserved; Java/Gradle child processes can dominate memory. |
| Reuse completed canonical records after interruption | Source/executable/fixture hashes checked before continuing with the public suite's exact commands/settings. Interrupted repetition excluded and rerun; all 133/391 comparable records complete. | Interruption and continuation stay distinct in provenance. Reader's interrupted final reading stress is restarted in full. |
| Increase deadlines for older flakes | Not done. Several fixtures receive actual request/worker/render barriers; other old failures do not independently reproduce in targeted repeats. | Repeat passes are evidence, not a proved root cause. Trace any recurrence. |

The fresh final full gate passed on `ff217fc`: strict default/adapter workspace lint, three panic-site
ratchets, workspace/integration/doc checks, six serial memory checks, 261 Diff GUI, 199 Reader GUI,
201 adapter parity and 75 Python collector tests (74 passes, one platform skip), plus standalone
terminal releases and unchanged stripped-size limit. All failed/intermediate/inconclusive experiments,
raw samples, source/executable identities, configuration and actual durations remain under ignored
`perf-results/editor68/`. These are retained local evidence, not public download links. No Mac/Wayland,
physical presentation, hardware GPU or fresh Kotlin pass is implied.

The final reading stress completed 900.20 seconds/987,042 iterations. First/final settled-window
medians were 32.14/33.22 MiB, versus baseline 29.65/29.20 MiB; the roughly 4 MiB final residency
increase remains a cost. Integrated editing completed its full 900 seconds with exact draft/disk,
completion/Undo and temporary-comparison release assertions. Template materialization, actual
external formatter traces, the optional real-Tokio supplement and focused alternating comparisons
are complete, and final artifact/corpus checks pass. The unchanged absolute performance gate
remains failed: view construction also fails on the baseline, and the original candidate regex search
exceeded its 25 ms ceiling; all results and the alternating search comparison remain explicit.

Ordinary GUI editing repeats measured 162.69→207.71 MiB settled RSS medians. The original
55.69 MiB increase, repeated ranges, cached-operation increases, canonical mixed-throughput reduction,
growing-history memory peaks and candidate-only SQL/provider/template costs remain in the report.
One GUI repetition timed out waiting for Undo paint feedback; it is retained and excluded, and only
failed/incomplete repetitions were continued unchanged. Its cause remains unisolated; trace recurrence.
Allocation attribution and infinite-session leak freedom are not proved. **The single cost decision
is pending; no explicit performance exception is accepted yet.**


## Editor polish and bounded Markdown work — 2026-10-29

The editor polish pass adds optional shared Vim editing/relative gutters, token-preserving offline JSON
formatting, explorer speed search and Markdown source/preview styling in both adapters. The full local
gate, actual input/render parity tests and private-display exact-byte workflows pass. One outline-navigation
test timed out in an intermediate gate; its isolated repeat and two subsequent full gates passed without
changing the timeout. Native macOS and physical display latency remain unverified.

The initial full-document CommonMark source pass was rejected: a ~200 KB fixture retained about 8 MiB
extra in parser-worker anonymous heaps and 6.64 MiB extra settled GUI RSS. An additional allocator trim
did not recover it. Reusing the inline tree-sitter grammar for every small paragraph reclaimed memory
but increased parse time from roughly 46 to 152 ms, so that approach was also rejected. The final approach
uses the existing block tree to parse only individual paragraphs needing inline styling. Original byte
positions survive blockquote/list continuation prefixes; a synthetic prefix prevents heading/table inline
code from being reinterpreted as a code fence. Multiline emphasis, separate paragraphs, references and
heading/table code spans have regression coverage. Temporary parser work scales with the largest paragraph;
this is not a fixed memory ceiling for a pathological single-paragraph document.

Three alternating release pairs on ordinary 10k-line Rust editing measured GUI window mapping
320.57→310.64 ms, 30 Enter/Undo cycles at 5.25→5.21 CPU seconds, settled RSS191.67→191.85 MiB and
peak RSS197.55→195.74 MiB. Three standalone TUI schema-4 pairs measured first content5.12→5.25 ms,
pooled input feedback0.726→0.699 ms and settled RSS19.38→19.42 MiB. Each terminal stress ran about
10.01 seconds/123 cycles with exact bytes, idle-output and terminal-restoration assertions. These small
sample differences do not establish a material ordinary-editing regression or a speedup. GUI mapping is
not complete paint; PTY feedback is not displayed pixels; RSS is not GPU memory or leak proof.

Raw samples, discarded experiments, debugger attribution, source/executable identity, collector configuration
and actual durations are retained locally under ignored `perf-results/editor-polish/` and
`perf-results/wayland-editing/`; the detailed local report is `perf-results/editor-polish/report.md`.
New-feature-only probes cover 10-second JSON and cached-tree workloads and grouped Vim Undo/Redo;
these are not before/after comparisons. A long-duration soak, real-provider latency and native macOS were
not rerun for this pass.

Final Markdown release pairs measured parse45.86→46.59 ms and GUI settled RSS192.23→192.57 MiB
(peak200.17→200.90 MiB), removing the earlier repeatable6–8 MiB residency increase. Richer highlight
arrays retain120,000 additional bytes for the ~200 KB fixture. Type-through-Save observation was
841.16→841.90 ms with fixed injection delays; GUI mapping303.52→320.67 ms includes20 ms observer
polling. Control-parser timing also varied, so no precise submillisecond regression or speedup is claimed.
Final full-gate and native-input checks passed on the rebuilt executable. The raw final comparisons are
`parser-final-comparison-*` and `wayland-editing/markdown-final-*` under `perf-results/`.

## Integrated terminal tabs — 2026-10-29

Lenz Code's Linux adapters now present independent terminal sessions through the shared core.
Alacritty 0.26 supplies the terminal model and portable-pty 0.9 creates the PTY; a core-owned,
nonblocking reactor bounds input, history and dynamic cell/control payloads. The stock Alacritty
event loop was rejected during source inspection because of unbounded pending input and blocking,
child-only shutdown. No shell, parser, history or terminal worker exists before the first terminal opens.

Review and real-PTY regressions caught shutdown cases that compilation alone missed: detached
cleanup could lose the last process exit, Quit All could stop an earlier window before every window
consented, and an already-finished reactor could strand a close acknowledgement. The final close
protocol waits asynchronously for all consent and then for owned-session termination/reaping.
GUI history shortcuts, mouse motion/outside releases and file-menu context identity have actual
adapter input regressions. The final complete `scripts/ci-local.sh` gate passed, including actual
Diff/Reader GUI tests, TUI and combined parity checks, memory checks and collector tests.

Retained baseline `2ef2732` and final release binaries ran on the same machine. The terminal panel
stayed unopened for ordinary comparisons: three paired GUI editing runs (100,000 lines, 30 rounds),
five TUI pairs (10,000 lines, 30 inputs and ten-second navigation stresses), and a separate production
GUI mapping observer (three measured pairs after three warmup pairs).

| Measurement | Baseline | Candidate |
| --- | ---: | ---: |
| GUI warm window mapping | 96.87 ms | 96.05 ms |
| GUI edit first XDamage, pooled median | 3.250 ms | 2.222 ms |
| GUI settled RSS median (range) | 248.75 MiB (247.36–252.12) | 250.80 MiB (243.72–251.50) |
| TUI first content | 5.789 ms | 5.535 ms |
| TUI input first bytes, pooled median | 0.741 ms | 0.703 ms |
| TUI settled RSS median (range) | 19.77 MiB (19.16–20.09) | 20.02 MiB (19.08–20.27) |

The initial mixed GUI/TUI runs suggested slower candidate TUI feedback; two isolated TUI pairs did
not reproduce it. All five pairs remain in the summary. Neither the timing changes nor overlapping
RSS ranges establish a speedup, allocation attribution or absence of a smaller cost. TUI idle CPU and
output were zero in every measured idle interval. Mapping uses 2 ms polling and is not completed
paint; XDamage/PTY feedback is not physical display latency. A production startup attempt using the
marker-based collector was invalid because the retained baseline intentionally has no perf-probe
markers; the external mapping observer preserves production binaries and records different semantics.

Separate feature-only probes use small disposable documents and different producers; they are not
before/after comparisons with the editor fixtures above. Production GUI output ran 15.028 seconds
with 15 resizes, 28 tab switches and five exact quiet-tab command effects while output continued.
Parent peak/settled RSS was 193.14/178.70 MiB; saturated CPU averaged 72.29% of one core and settled
CPU was zero. Command effects include fixed synthetic typing delays. The production TUI ran
15.000 seconds/18.36 million completed changing lines, opened a second session in 19.06 ms and
completed its command in 15.94 ms during hidden-tab output; parent RSS ended at 20.52 MiB with
no final-quarter growth. Its half-second idle output and CPU were zero, and confirmed exit restored
termios and ended owned work. Both adapters preserved exact fixture bytes.

The release core probe completed 60.001 seconds, 3,726 checked frames/wakes, 595 resize/selection/
scroll cycles and eight start/stop cycles. Parent RSS started at 8.30 MiB and reached 19.95 MiB sampled
peak, VmHWM and settled; parent/producer CPU was 39.56/59.85 seconds. Grid/history/input bounds,
reaping and an unrelated sentinel passed. The first ten-second schema-1 run omitted cleanup from its
peak; it remains explicitly incomplete. Schema 2 separates sampled RSS peak from VmHWM and includes
cleanup. The TUI collector's first attempt failed before launch on an environment duplication; it is retained.

The production private-display acceptance also checks paste waiting for Enter, independent directories,
an exact local DuckDB result, installed Codex/Claude/psql help and real window-close confirmation with
HUP/TERM-ignoring work. Native harness retries corrected private mise trust prompts, an incorrect close
action and focusing before mapping; no application code was changed for those harness corrections.

Raw samples, collectors, source/executable identities, configurations, all failed/inconclusive attempts
and the detailed report are local ignored evidence under `perf-results/terminal/` and the sibling
`terminal-backend-release-stress-schema2-60s*` files. The normal TUI dependency graph and both TUI
binaries' symbol tables contain no GPUI. Native macOS/other-platform ownership is unavailable pending
verification; native Wayland terminal input, physical presentation, GPU memory, authenticated agent
conversations and a longer soak remain unverified. RSS and these short runs are not leak proof.

A review found that terminal parsing stopped after every byte of 128 or above, so each UTF-8
continuation byte paid a parser stop, a response-queue lock and a combining-mark check. It now stops
after each complete non-ASCII scalar, which keeps the combining-mark bound. A standalone release probe
replays the same split pattern on Alacritty 0.26 with 120×40 grids and 4 KiB chunks. It does not run
the Lenz executable and excludes the control filter and frame projection. Medians of seven runs:

| Output | One advance per chunk | Per-byte stops | Per-scalar stops |
| --- | ---: | ---: | ---: |
| ASCII lines (21.2 MB) | 198.9 MB/s | 194.0 MB/s | 192.4 MB/s |
| Box drawing, CJK and combining marks (24.0 MB) | 329.6 MB/s | 50.2 MB/s | 119.7 MB/s |

**Kept.** The ASCII difference is within run-to-run variation. Stopping only after zero-width
scalars would need decoding in the filter loop and was not tried. Snapshots for hidden tabs, which allocate
a `String` per cell at up to 60 Hz, remain an untested candidate.


## Terminal interaction refinements — 2026-10-29

Terminal tabs now accept per-session names through the shared command catalog and both adapters.
The name is captured by terminal identity, validated centrally, and survives Stop/Restart without
changing the shell, directory or history. GUI header widths use display columns; a real adapter
regression first reproduced CJK-name clipping and then passed with the shared Unicode-width helper.
Selected LF/CRLF endings occupy one display-only cell in both editors; source, endpoints and exact
clipboard bytes stay unchanged. Search Everywhere uses a solid caret at the native shaped advance,
with clipped overflow reveal. TUI Double Shift rejects held-repeat events and uses the host's
modifier reporting; Ctrl+K remains the fallback.

Terminal Find uses Ctrl/Command+F in the GUI and Ctrl+F in the TUI, Enter/Shift+Enter, and Escape.
The core owns the literal query and lifecycle; a bounded worker matcher searches exact base and
combining scalars across soft wraps. Alacritty's existing search was rejected after a confirmed
combining-mark omission. A private streaming KMP matcher uses O(query-length) storage, no history
copy, and no scans on output or repaint. New output/resize invalidates coordinates until Enter.
Review also caught path drops reaching shell input behind Find; the core now refuses them while
Find owns input. Natural shell exit remains searchable; explicit Stop/failure retains only a frame.

The final full `scripts/ci-local.sh` passed after the width fix, including strict Clippy, panic
ratchets, core/workspace, actual Diff/Reader GUI, TUI/parity, memory and Python collector checks.
A production private-display probe passed ten checks, including Rename/Find, selected empty-line
and Double Shift screenshots, exact SQL, offline CLI help and owned-work cleanup. Screenshots were
visually inspected. Raw reporting-host bytes also passed through the final TUI's actual crossterm
parser: left/right Shift taps work, repeats do not, source bytes stay unchanged, Ctrl+K works and
terminal modes restore. This is not proof of every host emulator or SSH/multiplexer path.

Retained releases bracket the follow-up work; source manifests distinguish their working trees
although both share HEAD `2ef2732`. Final GUI warm mapping measured **97.00→96.13 ms** over three
pairs after three warmup pairs, with overlapping ranges. Across five TUI pairs, first content was
**5.321→5.611 ms**, input first bytes **0.974→0.760 ms**, and settled RSS **22.09→19.83 MiB**.
These observations do not establish a speedup or exclude smaller costs. Mapping is not first paint;
PTY bytes and XDamage are not physical display latency.

GUI edit feedback needed several controlled follow-ups. The original 1 ms polling observer showed
a small shift; socket-ready schema 2 retained the input, XDamage endpoint and byte assertions but
removed polling quantization. Its three edit differences were +0.061–0.192 ms, with mixed Undo/Redo.
A same-binary A/A edit pair was tight while Undo varied strongly. Schema 3 then held the exact
absolute fixture path and rebuilt private XDG state between processes, recording reports elsewhere.
The pre-width candidate repeated at **1.097 and 11.867 ms**; retain the large result. Frame-phase
aliasing is a plausible explanation, not a demonstrated cause. Schemas/fixtures are not pooled.
The final same-path ABBA block used the rebuilt binary, 100,000 lines and 30 measured rounds:

| Run | Edit first XDamage | Undo | Redo | Settled RSS |
| --- | ---: | ---: | ---: | ---: |
| Baseline A1 | 1.320 ms | 2.156 ms | 8.828 ms | 204.60 MiB |
| Final B1 | 1.007 ms | 1.966 ms | 8.856 ms | 204.01 MiB |
| Final B2 | 2.620 ms | 2.147 ms | 8.799 ms | 210.20 MiB |
| Baseline A2 | 2.556 ms | 6.235 ms | 10.269 ms | 226.07 MiB |

**Precise GUI edit-latency preservation remains unverified.** Final differences vary in direction;
this series establishes neither a dependable slowdown nor a speedup. No speculative production
optimization was made to chase observer/process variation.

Final GUI output stress ran **15.031 seconds**, with tab switches, resizes and exact quiet-tab
command effects: **75.04%** parent CPU of one core, **195.61/182.06 MiB** peak/settled RSS, versus
baseline **75.98%** and **194.78/180.43 MiB**. Settled CPU was one tick over the two-second interval
in both. TUI output stress retained three 15-second pairs. An initial CPU increase on unequal
throughput did not recur: normalized repeat CPU per million completed producer lines changed
approximately **−1.3% and +0.4%**, with near-equal throughput. All TUI idle output/CPU was zero,
final-quarter RSS was stable, bytes and ownership/mode restoration passed. Single GUI pairs and
these short runs do not establish allocation attribution or leak freedom.

The release Find model probe recorded 480 queries over 10,000 history lines and 32 maximum-retention
queries (512×256 viewport plus 128 history rows, eight marks/cell, 1,021-byte repetitive-prefix miss).
Maximum-retention median/max search was **2.911/3.275 ms**; RSS **56.45→56.57 MiB**. A separate
**10.033-second** output probe recorded 623 query-feedback samples at **20.138 ms median** and
an exact input acknowledgement at **10.139 ms**. Its 10 ms polling and coalesced output mean feedback
is not completed-search or display time. Final quiet matching and shutdown passed.

Local ignored evidence is under `perf-results/terminal-polish/`: detailed report, raw samples and
commands, all failed/inconclusive attempts, source/executable identities, prior binaries, native
screenshots and review repro. Earlier samples remain tied to their earlier binary; final GUI mapping,
fixed-path editing and terminal-open stress use the rebuilt final binary. Native Wayland/macOS,
physical presentation, GPU memory, authenticated agent conversations and longer soaks remain
unverified. Linux terminal ownership and host modifier-reporting limits still apply.

## 0.0.7 release comparison (2026-10-29)

Paired release runs against `v0.0.6`; tables and commands are in the
[0.0.7 performance report](code/release-0.0.7-performance.md).

| Experiment | Outcome and evidence |
|---|---|
| Throttle results-row rebuilds during a streaming project search to once per 50 ms, counting folder children without a hash set | **Kept.** TUI search-to-done on 9,000 matches in 1,800 files ~21 → ~18 ms; Down+frame unchanged (0.12–0.13 ms). The final rebuild still runs on completion, so the finished list is exact. |
| Attribute the search-to-done increase since 0.0.6 (TUI 6.5 → ~17 ms, GUI 7.7 → ~26 ms) | **Attributed, not fixed.** A profile shows SHA-256 per searched file, used for stale-result identity added with editing; present before the results-panel changes. Revisit with a cheaper identity (size + mtime first, hash on mismatch) if large-project search latency matters. |
| Replace that SHA-256 with XXH3-128 (`twox-hash`, already in the lock) | **Unsuccessful; reverted.** Three release runs each: TUI search done 17.0–18.3 ms, GUI 23.8–26.2 ms, the same as with SHA-256 (17.0–19.0, 25.3–25.9). Only files with matches are hashed, and the hash is not what costs the time; the earlier attribution was wrong. A whole-process profile of the probe is dominated by tree-sitter query setup and ratatui drawing, not the search workers, so the remaining increase is not attributed. Samples: `perf-results/release-0.0.7/results-panel/*-xxh-*.jsonl`. |
| Terminal input stalls under a burst (QA: the caret stopped mid-burst and caught up on the next key) | **Fixed.** A PTY probe typing 3,000 characters in one write stopped after exactly 1,024 and released 1,024 more per later key: crossterm 0.29's mio source reads one 1 KiB chunk per edge-triggered readiness and returns its first event, leaving the rest unread. Its `use-dev-tty` source polls level-triggered (`filedescriptor`, already in the lock; `select` on macOS). The burst now completes in 0.62–0.85 s with no output gap over 2 ms. Three paired collector runs, old then new: input feedback median 0.78–1.01 vs 0.78–0.95 ms, stress input 0.80–0.85 vs 0.80–0.86 ms, first content 23.3–23.9 vs 23.5–24.1 ms, settled RSS 50.0–50.2 vs 50.8–51.8 MiB (about 0.8 MiB more). A burst still redraws once per key (about 3,800 keys/s); coalescing input before a draw is untried. Samples: `perf-results/release-0.0.7/input-burst/`. |
| Lenz Diff 0.0.7 against 0.0.6 (full suite, two alternating pairs) | **No reproducible regression above a millisecond.** Five of 391 metrics rose 10% or more in both pairs, all under 0.5 ms except one GUI merge-undo outlier (6.4 → 29.7, then 7.5 ms). A 0.0.7 build without `use-dev-tty` measured with the standalone TUI and workflow collectors overlaps 0.0.6 and 0.0.7 on input, resize, startup and RSS; only the history filter stayed about 0.15 ms higher with the new source (inconclusive). The release report has the table. |
| Attribute GUI startup +18 ms and TUI 100k-line RSS +14 MiB | **Attributed to the integrated-editor branch.** A TUI binary from before the results-panel changes already measured 22.6 ms first content and 50.2 MiB settled. The TUI memory cost was accepted earlier; the startup cost is reported for this release, not bisected across the 726 commits. |
| GUI edit collector against 0.0.6 | **Not comparable.** 0.0.6 cannot edit, so the collector fails with no paint feedback; 0.0.7 values are recorded alone. |

## 0.0.8 release comparison (2026-10-30)

Paired release runs against `v0.0.7`; the table and commands are in the
[0.0.8 performance report](code/release-0.0.8-performance.md).

| Experiment | Outcome and evidence |
|---|---|
| gpui v1.24.2 → v1.26.2 with the dependency updates (Code and Diff GUI, Code and Diff TUI, two alternating pairs) | **No regression of a millisecond or more.** Code GUI open 158.6–160.8 ms against 159.6–160.0; Diff GUI first paint 252–253 against 250–251.5 ms; Code TUI first feedback +0.7 ms and Diff TUI input +0.3 ms in both pairs, recorded and not pursued; Code GUI edit-run peak RSS +1–3 MiB. |
| Diff terminal first-paint marker | **Collector fix.** Since 0.0.7 the header names the comparison, so `tui-bench.py`, `markdown-bench.py` and `crash-reporting-check.py` waited for a `Lenz` that never came; they now wait for the status line's `F2 details`. Both builds were measured with it. |

## Journey input and comparison entry (2026-11-08)

The reader and Diff journey fixes share a borrowed, caret-aware input viewport. It walks backward only
through the visible prefix, then forward to the viewport edge; the initial full-prefix scan was replaced
before final measurements. A million-character input and combining/emoji boundaries are covered by
correctness tests. GUI and terminal adapters keep their own shaping and cell placement.

Release baseline `0baf705d8405a33543dfc73616f6551a98502b54`, repository profiles unchanged, four jobs;
terminal binaries built separately from GUI features. Three private-X11 trials per GUI workload and
three owned-PTY long-query trials include a 20-second input/resize loop. Long-query first feedback was
22.82→23.36 ms in the GUI (XDamage), 0.268→0.319 ms in the TUI (PTY bytes). Every fixed trial exposed
edits at Home; every baseline trial reproduced the hidden prefix. Original file bytes and terminal
restoration remained exact. Ordinary GUI paging changed 8.19→8.68 ms (Code), 8.97→9.26 ms (Diff).

Alternating warm Diff first-paint samples were 182/156/127→125/127/125 ms, with settled RSS
145.5–146.3→146.2–146.4 MiB. This is not a speedup claim. An initial Diff TUI startup outlier did not
repeat: baseline repeats 13.25/6.31/6.70 ms, fixed 6.45/5.17/5.99 ms. GUI mapping is a different,
noisy endpoint; Code first-readable content was not measured. Code GUI RSS initially rose about
3 MiB, but baseline repeat 134.04–136.04 MiB overlapped fixed 135.21–135.88 MiB.

Code TUI's small RSS increase remains: roughly 0.6–0.8 MiB of file-backed pages in repeated search
runs, with anonymous RSS about 2.3 MiB in both. Ordinary 20-second paging measured total RSS
16.01→16.68 MiB. This is an unresolved executable-residency difference; full memory preservation
is not established. A bounded ASCII shortcut and a cross-crate inline hint gave no useful improvement
and were removed. The ASCII trial used a Code-TUI-only feature graph, so its memory comparison is
inconclusive; the inline trial used the matching two-terminal graph. The simpler bounded Unicode
implementation remains.

Ignored local evidence is under `perf-results/journey-fixes/`: source and executable identities,
retained baseline and initial candidate binaries, raw timings and actual durations, native screenshots,
full local gate, final constructor/input tests, failed attempts and the detailed validation report. The
original GUI wrapper's elapsed field includes settlement/screenshot time; its timeline bounds the
stress interval. The final Reader change after the measurements makes compact forms include exactly
240 px so their error remains visible; final functional replay is separate. Native Wayland/macOS,
hardware GPU memory, physical presentation, and longer soaks remain unverified. RSS is not leak proof.


## Search and popup text editing — 2026-11-09

Shared one-line selection and edit commands now cover Reader/Diff search and popup fields in both adapters. GUI clipboard transport and terminal cell presentation remain separate. Cursor-only movement/copy does not restart query workers; cursor banks are bounded to two active fields. Paint snapshots borrow or copy only the visible range, hidden characters are displayed safely, and GUI carets account for fallback-font advances. Compact Find gives its query priority over counters/options.

The retained baseline includes the preceding journey fixes and `diff show`, with unchanged Cargo profiles. TUI payloads were captured from standalone builds; GUI builds use the same package feature union as that baseline. Full local CI passed, as did real X11 clipboard/keyboard checks and PTY Unicode/resize/cleanup checks.

Evidence: `perf-results/popup-inputs/validation.md`, `metrics.json`, source/binary identities, native screenshots/events, PTY raw output, and initial/paired performance samples. Paired terminal search feedback was 0.314 → 0.315 ms. Repeated source-navigation stress was 0.696 → 0.726 ms (initially 0.673 → 0.760 ms), so a small feedback cost remains in that workload. Reader GUI mapped-window and damage timing samples varied by run. Fixed-viewport anonymous RSS overlapped; approximately 1.4 MiB more executable pages remain resident (smaps), with approximately 1.4 MiB higher total RSS in that diagnostic. This residual is reported, not called zero overhead. There is no new unbounded field history/cache. RSS does not measure GPU allocation or prove absence of leaks.

Early native harness assertions relied on OCR and a simple terminal screen approximation; the final checks use exact clipboard bytes plus adapter cell/paint assertions and inspected screenshots. The 20-second sustained runs passed; longer leak runs, native macOS/Wayland and physical-display timing remain unverified.

## Review fixes after 0.0.13 — 2026-11-09

Save completion now retains recovery for newer dirty edits against the baseline actually written, including Save As. Comparison and typed Open Path inputs preserve exact whitespace. Search/popup fields use isolated native preedit with UTF-16 ranges and shaped click/Shift-click geometry; queries change only on commit. Stale callbacks, modal dismissal, focus loss, replacement limits and reserved Alt shortcuts have explicit regression coverage. Registered macOS Option input goes through AppKit so spacing accents can remain dead keys; reserved shortcuts reach the application first. The short comparison chooser keeps its fields and mode controls above its footer.

Linux's empty replacement of the marked range cancels preedit without deleting the original selection. A physical key name with no committed character stays outside text insertion, including when preedit arrives before the raw key event. Production private-X11 replays verify exact dead-acute + `e` → `é`, independent UTF-8 clipboard paste/copy, emoji grapheme selection/cut, field switching and 240 × 180 layouts. Reader drafts and all fixture bytes stay unchanged. The compact standalone chooser exposes both fields, modes and footer at that size and retains a trailing-space path exactly.

Folder listing retains size/CRC-32/path metadata instead of whole deleted files. Fingerprint matches are verified byte for byte, including real CRC collisions. A 1 MiB total cache, with a 4 KiB per-file cap, preserves the small-file path; two reused 64 KiB buffers handle larger bodies. The index still scales with the number of paths. Duplicate pairing order, empty-file behavior, links, short reads and proc-like files retain their semantics.

The paired detector probe compiles the previous detector and the new one in the same release test executable. Seven alternating pairs measured 128 MiB of renames at **231.50 → 74.94 ms**, peak RSS **138.49 → 7.02 MiB**; pure deletions at **167.73 → 35.79 ms**, **134.59 → 7.03 MiB**; 64 MiB of unchanged paths at **36.13 → 25.04 ms**. Every comparison signature matched. These endpoints include inventory, equality and rename pairing, and exclude archive expansion and frontend painting.

The initial streaming implementation added about 1.5 ms on 100 × 1 KiB renames. Reusing buffers and the bounded tiny-file cache addressed that cost. A 31-pair repeat measured small renames at **14.45 → 14.43 ms** and unchanged paths at **14.17 → 14.00 ms**. Paired differences varied in sign; this is not a speedup claim. The final repeated-process stress lasted **20.18 seconds / 61 pairs** with identical signatures; it does not establish long-lived application leak freedom.

A separate absolute native-model probe ran two 20-second workloads. Its callback bundle (UTF-16 selection/context, marked range and bounded paint projections) measured about **0.007 ms median** on a 512-byte query, and **9.50 ms median / 10.95 ms p95** on a million-byte query. Native surrounding-text replies contain at most 4 KiB and paint results are viewport-sized; a marked projection can temporarily copy up to 4 KiB on each side of its bounded preedit. UTF-16 mapping and marked-source validation still scan long queries. This is an absolute model measurement, with no previous native-field implementation or GUI/display endpoint to compare against.

The final full local CI gate passed, including workspace, GUI, terminal parity, serial memory and Python collector checks. Production binaries exclude test/probe features. Frontend comparisons use the same normal release package feature graph as the retained baseline; terminals were built separately. That baseline reports 0.0.12, but its runtime source matches 0.0.13 before these fixes, apart from version metadata. The published 0.0.13 distribution uses a different LTO profile and was not used for timing comparisons.

| Frontend workload | Baseline → fixed | Interpretation |
| --- | --- | --- |
| Diff Find, six alternating runs with 20-second final trials | 17.84 → 17.66 ms median first XDamage; anonymous RSS 61.70–61.93 → 61.35–61.80 MiB | No measured regression; total RSS ranges overlap. |
| Reader navigation, same alternating schedule | 8.69 → 8.59 ms first XDamage; total RSS 135.07–137.91 → 133.92–136.82 MiB | Ranges overlap; mapped-window timing is noisy and does not measure first readable content. |
| Reader long search, initial 20-second input/resize pair | 22.69 → 23.26 ms first XDamage; RSS 132.82 → 134.73 MiB | Repeated because of the memory increase. |
| Long search repeat, ABBA order, fixed 640 × 480 settlement | Baseline 22.93–23.35 ms / 132.05–136.02 MiB; fixed 22.51–22.77 ms / 132.50–134.14 MiB | The initial memory increase did not repeat consistently; raw anonymous/file/shared splits are retained. |
| Reader terminal long search | 0.320 → 0.311 ms first PTY bytes; RSS 14.50 → 14.49 MiB | Exact edited prefix and terminal restoration passed. |
| Reader terminal navigation, original then reverse-order repeat | Stress feedback 0.703 → 0.722 ms, then 0.732 → 0.652 ms | No consistent latency increase. Settled RSS remains about 0.10–0.21 MiB higher in these two pairs; this small residual is unassigned, not called zero overhead. |
| Diff warm startup, three alternating samples | First paint 117–138 → 118–151 ms; settled RSS 144.0–144.6 → 144.0–144.8 MiB | Overlapping ranges; no speedup claim. |

Each sustained frontend run lasted at least 20 seconds; the raw durations, samples and fixture assertions are retained. XDamage and PTY bytes are first-feedback endpoints, not completed actions or physical display latency. The fixed-viewport search repeat records its changed settlement method separately. An early native replay used a test-support binary that disables background updates; that run was discarded, and the final functional replays use production release executables.

Ignored evidence is under `perf-results/fix-review-0.0.13/`: source/binary identities, failed and final regression runs, folder probe variants and raw samples, and native-model samples. Native macOS and Wayland input methods, physical displays and long-duration leak behavior remain unverified. Linux input-handler tests establish transport and state behavior, not native Mac release acceptance.

## Archive editing and recovery checks (2026-11-09)

Code now browses ZIP and TAR containers, including gzip, bzip2, XZ and Zstandard wrappers and nested
archives. Members use ordinary drafts, editing, Undo/Redo and captured Save receipts. Structured archive
locations keep virtual member names separate from physical paths; no files are extracted. One writer
per canonical outer container serializes member saves, rebasing only siblings that shared its confirmed
prior bytes. Unsupported preserving rewrites stay read-only; valid text can be exported with Save As.
Restart recovery retains member identity, encoding and draft text. Container writes use guarded atomic
replacement with no in-place fallback, and uncertain outcomes keep the draft and expose rechecking.

The rigorous review fixes also cover stale selective Undo after external reload, stale hunk menus,
exact path whitespace, dirty canonical aliases and Save As reservations, per-tab Find cursors, XKB Escape
cancellation, grapheme-safe word motions, bounded native replacement, launch-relative Git pathspecs,
commit-history anchors and narrow terminal dialogs. Recovery scanning now retains the newest bounded
tail instead of collecting every record first; presentation titles cannot invalidate recoverable work.

The local checks passed: workspace tests, all three panic budgets, both strict lint configurations,
six serial memory checks, Diff GUI tests, Code GUI tests (309 passed), terminal parity (309 passed),
77 Python collector tests (one conditional skip), standalone terminal builds and the stripped Diff size
gate. The final GUI-union Diff binary is 69,054,304 bytes stripped. Several early runs found test
readiness/geometry errors and workspace disk exhaustion; their logs are retained. Final GUI waits
observe completed source/listing loads and fresh hit geometry, without weakening byte assertions.

Production private-X11 and owned-PTY replays cover actual constructors, typing, Unicode paste,
copy/paste, Undo/Redo, Save and reopen, nested saves, preserved siblings/comments/metadata and small
dark/light error/retry/empty/close routes. Separate pre-archive production replays verify the review
fixes. All owned processes/displays closed and terminal attributes were restored. Native macOS and
Wayland composition remain unverified.

Performance uses the retained 0.0.13 review baseline and normal release builds with matching package
feature unions; terminals were built separately. No compiler, other benchmark or unrelated OCR workload
ran during measurements. First XDamage and PTY bytes measure first feedback, not completed display
frames. Startup uses fresh processes with warm filesystem caches; memory samples are taken after the
workload. These are not hardware display measurements or leak proof.

| Ordinary workload | Baseline → candidate | Observation |
| --- | --- | --- |
| Diff Find, six alternating runs | 19.29 → 19.05 ms median first XDamage | Final runs lasted 20.09 / 20.09 seconds; RSS ranges overlap. |
| Code navigation, six alternating runs | 8.99 → 8.66 ms first XDamage | RSS 132.74–137.04 → 133.82–137.60 MiB; a small residency difference remains, not zero overhead. |
| Code long project search, initial pair | 23.44 → 22.89 ms first XDamage; RSS 131.13 → 134.66 MiB | Repeated because window settlement and RSS differed. |
| Same search, ABBA repeat settled at 640 × 480 | 23.04–23.33 → 23.05–23.19 ms; RSS 133.51–134.68 → 134.41–134.47 MiB | Ranges overlap; the initial 3.53 MiB increase did not repeat consistently. |
| Code terminal long search | 0.352 → 0.354 ms first PTY bytes; RSS 14.86 → 15.45 MiB | About 0.49 MiB of the 0.58 MiB increase is file-backed; anonymous RSS rises about 0.09 MiB. |
| Code terminal navigation | 0.699 → 0.657 ms stress feedback; RSS 15.82 → 16.45 MiB | Both sustained runs lasted at least 20 seconds; terminal restoration and fixture assertions passed. |
| Code terminal startup, ten alternating pairs after warmup | 9.11 → 7.62 ms median first content | Repeated after a single 8.28 → 11.30 ms pair; no consistent startup slowdown. |
| Diff startup, three alternating samples | First paint 126–136 → 121–128 ms; RSS 144.1–144.7 → 143.8–144.3 MiB | No speedup claim from this small sample. |

The direct word-stop probe compares the previous contiguous character algorithm with the new borrowed
4 KiB chunk implementation, in one executable. Five alternating pairs measured a million ASCII bytes at
4.663 → 2.797 ms and emoji/symbol input at 0.478 → 0.320 ms. A short-word sample initially measured
31.92 → 35.87 ns; ten further alternating pairs measured 29.30 → 29.21 ns, so that small increase was
not reproducible. Separate sustained ASCII runs each exceeded 20 seconds with equal results. Decomposed
Unicode words intentionally have different stops and are excluded from speed comparisons. The probe's
cursor declaration shim is unmeasured; the measured word/display source and executable hashes are retained.

Archive codec measurements use seven independent processes per format, 5,000 small files, a 4 MiB
random sibling and a 4 MiB repeated sibling. Listing/read/replace/reparse are completed in-memory API
calls; they exclude filesystem reads, atomic writes, UI queues and rendering. Replacement changes two
small members, checks untouched data/metadata and reparses the result.

| Format | List / selected read / replace / reparse | Retained index estimate | Per-process peak RSS |
| --- | --- | --- | --- |
| Stored ZIP | 3.323 / 0.039 / 22.349 / 4.409 ms | 15.76 MiB | 86.11 MiB |
| gzip TAR | 17.096 / 0.009 / 125.209 / 17.265 ms | 19.05 MiB | 128.19 MiB |
| Zstd TAR | 16.551 / 0.031 / 140.497 / 14.842 ms | 19.02 MiB | 124.41 MiB |

Peak RSS includes fixed input/expected buffers and the four-index cache phase. The browser budget is
four indexes / 256 MiB, with separately bounded tree metadata. A 32 MiB pressure-cache run completed
170 checked cycles in 21.118 seconds (21.267 seconds including process overhead), retaining at most
19.152 MiB of estimated cache data and peaking at 123.77 MiB RSS. First/last thirty sampled RSS medians
were 104.78 / 103.14 MiB. This finite run does not establish leak freedom. An independent Python/libzstd
reader verified outputs for all six supported formats; a corrupt unopened ZIP payload also confirmed
that listing and replacement of another member do not decompress it.

Archive peak RSS uses per-child Linux `os.wait4().ru_maxrss` (KiB). The first attempt stopped before
timing because `/usr/bin/time` was absent; the scratch collector fallback and unchanged workload,
profile/features, source/rlib/probe hashes, every raw sample and actual durations are retained. Evidence
is under `perf-results/archive-editor/` and `perf-results/fix-rigorous-2026-11-09/`, including source
archives, binary identities, final gate records, native screenshots, frontend repeats and word probes.

## Project replacement and symbol rename — 2026-11-09

Fresh-environment validation now covers the rebased PR #50 tree. The
[validation report](research/project-replace-rename-validation.md) records exact
sources, binaries, commands, normal Cargo profiles and raw evidence under
`perf-results/pr51/`. The complete local gate, 17 focused core checks, three actual
GUI/TUI input/render replays and normal production GUI light/dark replays pass.
An integration bug treated inactive retained dirty/undoable tabs as loading;
shared preflight now validates their actual buffers before publishing any edits,
then restores views without losing prior text, buffer identity or per-file Undo.
Scratch-picker, navigation and Save When Leaving a File integration are covered.

| Experiment | Result / decision |
| --- | --- |
| Process cleanup on a fresh environment | Eight lifecycle cases, the Rust Trace2 fixture regression and 100 synchronous commits pass. The full gate collects 817 orphans without forced cleanup; global zombies remain at one from an initial unsupervised checkout. No EAGAIN. Old 32,000-zombie runs do not validate this tree. |
| Same-machine normal release GUI comparison against main after PR #50 | Seven alternating measured launches: mapped-window median 107.256 → 104.197 ms, p95 118.858 → 144.431 ms. Three editing processes / 60 actions: first edit damage 13.047 → 13.096 ms; settled RSS 210.004 → 206.375 MiB and peak 210.004 → 210.883 MiB. Exact-byte Save/Undo/Redo pass. No speedup claimed from repaint timings. |
| Standalone TUI, eight alternating pairs | First feedback 7.559 → 7.426 ms, content 20.949 → 19.385 ms, pooled key feedback 0.805 → 0.806 ms. Each process scrolls at least 20 seconds, checks bytes, idle and termios. Settled RSS medians 46.146 → 51.062 MiB; peak 56.520 → 61.109 MiB. Both executables reproduce roughly 42/51 MiB settled modes; do not average them into a preservation claim. |
| Investigate higher initial TUI RSS | Six further short reload trials per build reproduce five high-mode/one low-mode processes in each, with medians 50.076 → 50.461 MiB. Separate glibc diagnostics estimate about 6.42 MiB allocated in both and about 32 MiB free arena space; trim changes residency. Diagnostic instrumentation/short stress are excluded from normal performance samples. Identical default RSS distributions and indefinite leak freedom remain unproved. |
| Create the workspace cancellation token lazily | Six shorter trials remain in the high residency mode, 50.359–52.012 MiB; no RSS reduction. Reverted. Patch, normal-profile build and binary retained separately. No production allocator tuning or profile exception. |
| Sustained 40-file / 4,000-edit replacement and per-file Undo | 4,220 cycles in 120.003 seconds. Prepare median/p95 2.332/3.551 ms, Apply 10.454/14.396 ms. Every draft, Undo and all disk bytes pass each cycle. Sampled RSS peak 26.910 MiB; quarter medians 22.748/23.965/25.176/26.176 MiB include retained probe samples and allocator residency. Candidate-only core work, not frontend/provider/Save latency. |
| Initial tool/header, adapter-fixture and native OCR failures | Retained and corrected: cached tools were outside PATH, matching Clang headers were missing, menu/overlap fixtures made incorrect geometry assumptions, and dark OCR needed contrast preprocessing. One obsolete gate and an initially mis-scoped preload diagnostic were interrupted explicitly. No failed application assertion was suppressed. |

Standalone terminal binaries exclude GPUI and use the normal release profile;
rebuilding the candidate with the exact baseline command yields the same measured
hash. Production GUI uses private Xvfb/Mesa lavapipe, so mapped-window, XDamage and
PTY feedback are distinct from physical presentation. RSS is not GPU accounting
or leak proof. Native macOS/Windows/Wayland, physical GPU/display checks, old-Git
container coverage and prolonged external-provider workloads remain unverified.

## Editor feedback, server setup and Find — 2026-11-10

The [validation report](research/editor-feedback-setup-search-validation.md)
records changes against merged PR #51 (`6f7a186`) and raw evidence under
`perf-results/editor-diagnostics-install-search/`.

| Experiment | Result / decision |
| --- | --- |
| Dirty syntax-error tab switching | Ordinary Java/Rust/Ruby round trips already pass on the base. A split retaining the same source reproduces missing colors on return: delivered analysis was deduplicated after the restored view cleared it. Share only exactly current peer syntax/semantic payloads; keep document text and view positions independent. Core and light/dark GUI/TUI input/render replays pass. |
| Easier language-server setup | Missing-server footer opens Install; F2 initially selects it. Existing Node can be selected before server installation. Both adapters expose the same preview, progress, cancel, details and retry. Real npm installation passes; fresh offline Ruby installation builds six official cached gems and passes validation/persistence. Live Ruby index and a Go module download are blocked by this environment; do not count them as successful live installs. |
| Prepare a borrowed literal scanner once per collection | Three independent normal-release process pairs / 21 samples per case: absent ASCII 7.174 → 1.974 ms, sparse sensitive 16.189 → 1.475 ms, common capped 0.742 → 0.460 ms, repeated-prefix absent 4 MiB line 11.961 → 0.151 ms. Keep the original iterator for dense lines and Unicode folding/regex. Exact ranges/caps/cancellation remain checked. |
| Enlarge the iterator / prepare work per line | Early probes showed dense and Unicode/regex costs; discarded. Final scanner stays local to bounded collection and leaves the public matcher/iterator representation unchanged. Earlier logs/hashes remain; not every transient experimental source snapshot was retained. |
| Compare against a private copy of old code in one executable | Inconclusive preservation evidence: even unchanged Unicode/regex paths differed because compiler context changed. Build the baseline root implementation separately in its own checkout/target. Independent root comparisons give dense 0.134 → 0.135 ms, Unicode sensitive 0.373 → 0.371 ms, folding 1.376 → 1.349 ms, regex 9.663 → 9.666 ms. |
| Six sustained scan processes | Each runs 20.001–20.014 seconds with exact old/new results. Sampled RSS 39.26–39.84 MiB; first-to-last growth at most 0.063 MiB. This is bounded stress evidence, not a leak proof. |
| Production TUI zero-hit query | The core completed the query but returned no repaint when there was no match to reveal. The native counter stayed pending until another input. A permanent test fails before the fix and passes afterward; rebuilt production TUI now paints completion without an extra key. Native paired timings must use the same bounded endpoint on both builds. |

All builds use repository Cargo profiles. Standalone terminal dependencies exclude
GPUI. Initial process health had one existing Git zombie; an unsupervised Go SDK
inspection added a detached telemetry orphan. Subsequent supervised checks retain
the same two PID-1 zombies without fork/thread failures. Preserve that distinction
in the raw process snapshots. Final frontend and full-gate results are in the report.

The complete local gate passes (2,958 workspace/serial-memory and 925 dedicated
adapter passes across overlapping invocations; 85 Python tests, one skip).
Three native TUI pairs measure completed Find/reveal **9.875 → 3.450 ms**, with
20.156–20.293 seconds of checked queries per process. A separate absent/present
candidate run lasts 20.399 seconds. Both binaries reproduce roughly 30/39 MiB
RSS modes, with at most 0.102 MiB settled-quarter growth; identical frequencies
and indefinite leak freedom remain unproved.

Original GUI attempts on both builds exposed an XDamage collector race: draining
after rearming could discard a late NonEmpty notification and suppress the next
paint signal. A deterministic private-Xvfb control reproduces it. Collector
schema 2 now drains before rearming; the final three pairs use that logic and
one controlled outside-Git fixture. Exact Save/Undo/Redo pass; pooled first edit
damage is 12.213 → 9.134 ms and settled RSS 165.359 → 161.812 MiB. Seven startup
pairs give first received client image 650.508 → 661.158 ms, with overlapping
ranges and pair differences in both directions. No GUI timing speedup is claimed.

After these measurements, an environment transition killed the eleventh gate's
outer supervisor with SIGKILL. Its surviving test session orphaned descendants
at PID 1; the new stopped baseline is 767 zombies. Eight lifecycle tests and 20
synchronous commits pass with no further growth. The final gate isolates its
supervisor session; report the interruption and subsequent counts explicitly.
A later semantic-test fix scopes cancellation to the pending definition request
ID while retaining successful navigation; leaving the file may cancel background
highlights. These are test/validation changes; measured production sources stay
unchanged.

The final isolated gate (ci-local-13.log) passes in 228.554 seconds, collects 821
orphans without forced cleanup and retains the same 767 PID-1 zombies. Its
Python suite includes the corrected collector definition. The Diff TUI closed
Markdown-view test now waits for its cancelled worker to unwind within the
existing bound and still requires weak ownership to disappear. Final reports
distinguish all failed/interrupted attempts from this passing gate.

## Code branch picker and workflow audit — 2026-11-10

The [audit report](research/code-branch-picker-audit.md) records the complete local
gate, native GUI/TUI replays, source/executable hashes and raw evidence under
`perf-results/app-audit/`. Final runtime files and both rebuilt Code binaries
match the validated `d7b5566` source/binaries exactly after reverting an experiment.
All builds use normal Cargo profiles; the TUI is built separately from GUI features.

| Experiment | Result / decision |
| --- | --- |
| Reuse branch metadata and remove per-worktree status scans from navigation inventory | Three alternating pairs, 1,000 generated local refs, three worktrees and 2,000 untracked files: usable choices 20.635 → 1.407 ms, pooled p95 27.019 → 2.025 ms. Six checked 20.002–20.073 second runs preserve files/refs/HEADs and restore the terminal. First bytes 0.727 → 1.354 ms now include actual cached choices rather than the loading placeholder. |
| Ordinary editor preservation, six pairs including reversed starting order | GUI ordinary first-XDamage feedback has a +0.646 ms paired median with mixed signs and lower pooled p95; sustained GUI editing has mixed signs. TUI ordinary/sustained paired medians rise about 0.038/0.050 ms with overlapping repeated ranges. No ordinary editing speedup or exact preservation claim; the user accepted the measured tradeoff on 2026-11-10. |
| Box the optional cold cache | Measured Session 16,312 → 16,152 bytes; State/Input/BranchesView unchanged. Nine balanced baseline/inline/boxed TUI trials pass. Box versus inline ordinary feedback is mixed/nearly equal; sustained feedback is higher in all three pairs. Reverted. Lower RSS mode does not establish an 8 MiB saving from a 160-byte layout change. Initial baseline ordinary timings overlap metadata hashing; direct inline/Box comparisons and stress do not. |
| Remove interleaved Saves in a separate GUI diagnostic | Six processes pass outside-timing exact Save/Undo-Save checks. Ordinary 22.666 → 22.213 ms and sustained 21.853 → 21.849 ms have mixed paired signs; the original upward tendency is not reproduced. Supports a Save/repaint confound hypothesis, not a proven cause. Weaker per-cycle buffer oracle and separate metric version are explicit; do not pool with full-Save samples. |
| Filtering and offscreen-row proposals | Empty-query folding and viewport-formatting drafts remain unapplied. No optimization benefit is claimed from uncompiled proposals. |

The audit fixes scratch focus/origin/filtering/number exhaustion, a deterministic
own-Save versus late-refresh race, missing Code native Quit wiring, native close
vetoes/hidden terminal questions and a pending-close repaint/resize feedback loop.
Final CI passes 2,980 workspace/serial and 941 adapter results across overlapping
invocations, plus 86 Python tests with one skip. Owned Linux light/dark/narrow
replays and four X11 close-consent scenarios pass. Actual AppKit/macOS delivery,
physical presentation, live provider campaigns and indefinite leak freedom remain
unverified. Existing Vim/installer gate failures whose exact cause could not be
reproduced retain stronger diagnostics; the report distinguishes them from
confirmed runtime defects and passing final validation.

## PostgreSQL parser on its own stack — 2026-11-20

libpg_query's depth check is inert (it never sets its stack base), so a left-deep expression such as
`SELECT 1+1+…` within the 256 KiB SQL bound overflowed a 2 MiB reader-job stack and aborted Lenz Code.
`postgres_assistance::diagnose` now runs the parse on a scoped thread with a 256 MiB stack reservation
(owner-accepted trade-off). Release `postgres_assistance_measurements`, two 60-second runs per executable
(the second pair back to back on a shared, loaded machine), 100 timed requests per operation:

| Metric | Before (run 1 / run 2) | After (run 1 / run 2) |
| --- | ---: | ---: |
| Syntax check median | 0.0009 / 0.0010 ms | 0.030 / 0.033 ms |
| Guarded formatting median (two checks) | 0.042 / 0.051 ms | 0.093 / 0.123 ms |
| Stress RSS, last sample | 8.9 / 9.1 MiB | 9.0 / 8.9 MiB |
| VmHWM | 8.9 / 9.1 MiB | 11.2 / 11.8 MiB |
| VmPeak (address space) | 144 MiB | 464 MiB |

Each check now pays a thread start and a 256 MiB mapping: about +30 µs, far below a frame. Settled RSS is
unchanged. Five worst-case documents at the bound (`+1`×131,000, `::int`×52,000, `NOT `×9,990, `- `×9,990,
`||1`×87,000), checked from a 2 MiB thread, complete in 0.11 s with a 106–108 MiB process peak, released
when the parser thread ends; before the change each aborted the process. Not measured: the `dist` profile,
native macOS, and first feedback through the full session.

## Syntax parse limits and grammar updates — 2026-11-20

Highlighting now stops a parse and its highlight queries after 10 s and shows that document as plain text, with a
limited syntax note (Lenz Code's Problems lists it); query cursors keep at most 1,024 in-progress matches. The time
check runs in tree-sitter's parse and query progress callbacks, which also poll for obsolete work. Release
`highlight::tests::perf` before the change (tree-sitter 0.27.1, no limits): 100k-line Rust parse and highlight
272/281/272 ms, parse with folds and 11,112 declarations 387/383/386 ms. With tree-sitter 0.27.2, three alternating
rounds with and without the query progress callbacks: parse and highlight 285/280/282 vs 281/274/281 ms, parse with
folds and declarations 389/402/392 vs 387/382/380 ms (about +10 ms, 3%, on a background parse; the parse callback
alone measured no change). Retained highlights 5.2 MiB throughout. Release runs of single-line inputs that take far
longer to highlight in full return plain text 10.0–10.2 s after the parse starts.

tree-sitter-sequel 0.3.12 and 0.3.13 (which fix a scanner leak across serialization) nearly double the SQL
grammar's parse table (17,329 → 32,966 states): the stripped release `lenz` grew from 69,088,160 to 80,021,536
bytes, over the 80,000,000-byte gate in `scripts/ci-local.sh`. tree-sitter-ruby is taken from upstream (0.23.1 plus
its heredoc serialization fix; its size effect was not measured separately, the 69,088,160 bytes above include it).

The Merge View now joins a one-sided insertion or deletion with the other side's change when repeated lines would
let it sit right next to that change (git conflicts there). Engine bench `merge-100k`, two alternating rounds on the
same machine, with and without the join: Default 63.5/65.2 vs 63.5/63.8 ms, Ignore 79.5/79.4 vs 79.2/79.2 ms
(medians of 11). No measurable cost.

## tree-sitter-sequel 0.3.13 and the stripped size budget — 2026-11-20

Lenz takes tree-sitter-sequel 0.3.13 (its scanner no longer leaks across serialization). Its SQL grammar, from 0.3.12
on, nearly doubles the parse table (17,329 → 32,966 states), and the stripped release `lenz` grows from 69.09 MB to
about 80.02 MB (69,088,160 → 80,021,536 bytes). By owner decision the stripped-size budget in `scripts/ci-local.sh`
(and the manual CI workflow and release checklist) rises from 80,000,000 to 85,000,000 bytes. Runtime: a generated
100,000-line, 5.5 MiB SQL file, parsed and highlighted in release (median of 7, two runs each): 0.3.11 1,190 / 1,064 ms,
0.3.13 1,066 / 1,087 ms; no difference beyond run-to-run spread. Not measured: memory while parsing SQL, the `dist`
profile, native macOS.

## 0.0.18 hardening costs and zip member comparison — 2026-11-20

0.0.18's hardening traded speed for correctness in four places. Each was measured when it landed, on one Linux
machine that was loaded by other work at the time: the archive, PostgreSQL and SVG figures in release builds, the
folder-listing figure by timing the git commands each listing runs:

| Change in 0.0.18 | Before → after (median) | Method |
| --- | --- | --- |
| Archive member identity: size + SHA-256 of the extracted bytes, never a stored CRC-32 or listing | zip 5,000 × 2 KiB **3.4 → 46.9 ms**, 32 × 2 MiB **2.9 → 113.2 ms**; gzip tar 28.4 → 39.1 and 64.5 → 119.3 ms; stored-block Zstd tar 18.8 → 29.9 and 58.4 → 162.6 ms | `LENZ_ARCHIVE_PROBE` v1, `ChangeSet::load`, seven alternating process pairs |
| PostgreSQL syntax check on its own 256 MiB-stack thread | about **1 µs → 30 µs** per check | [section above](#postgresql-parser-on-its-own-stack--2026-11-20) |
| Folder listing inside Git: explicit excludes, then a second `ls-files -o -i --directory` for `.gitignore` files that ignore themselves | **1.80 → 4.14 ms** per repository level (each submodule or nested repository lists again) | 5,001 tracked files beside an ignored `target/` of 200,000 files and `node_modules/` of 50,000, git 2.56, 15 runs |
| An SVG comparison keeps its source beside the rendering | load **109.3 → 111.7 ms**; the source line diff then runs after first paint (29.7 ms) | 2.3 MB SVG of 40,000 `<rect>` lines, in-process, seven runs |

**Rejected then:** listing the self-ignoring `.gitignore` files without `--directory` took 63.7 ms on the
same fixture, because git descends every ignored folder. **Not measured then:** the TUI's background syntax
parse of SVG source, GPU memory and RSS for the SVG change, frontends for the others.

**Kept: unchanged zip members are not decompressed.** Comparing two zips decompressed and hashed every member
on both sides. Now, for a same-name pair whose compression method, general-purpose flags, sizes, CRC-32 and
stored (still compressed) bytes are all equal, both members are left out without being read: the decoder gets
equal inputs, so they extract to equal content or fail alike. Equality never rests on the CRC-32. Every other
member, one-sided ones included, is still decompressed (the reader checks its CRC-32) and fingerprinted by
SHA-256, so renames still pair by content, and a zip repacked at another level still compares by content.
Header checks still run for every member: names, duplicates, encryption, compression methods this build cannot
decode, and the 2 GiB unpacked limit, charged with a skipped member's stated size. Tests cover equal size, CRC-32
and compressed size with different bytes (stored members), equal stored bytes under another flag or method,
renames beside skipped members, unchanged encrypted and unsupported-method members, and that the stored bytes
compared are the crate's raw reader's. Fingerprinting also reuses one 64 KiB buffer per listing; zeroing a new
one per member cost more than hashing a 2 KiB member.

`LENZ_ARCHIVE_PROBE` v2 (adds `repacked.zip`, the same pair with the new side deflated at level 1, so every
member is decompressed; adds absolute `peak_rss_mib`). Six alternating process pairs in ABBA order, eleven
loads each after a warm-up, 1-minute load average 2.4–4.4; median of per-process medians (range):

| Case | Before | After | Peak growth per load, MiB |
| --- | ---: | ---: | --- |
| zip 5,000 × 2 KiB | 45.20 (44.02–46.43) ms | **4.50** (4.20–4.74) ms | 0.0 → 0.0 |
| zip 32 × 2 MiB | 111.79 (110.47–116.06) ms | **7.23** (7.07–7.86) ms | 0.0 → 0.0 |
| repacked zip 5,000 × 2 KiB | 43.34 (42.69–45.22) ms | 42.65 (40.95–44.19) ms | 0.0 → 0.0 |
| repacked zip 32 × 2 MiB | 134.96 (134.20–138.93) ms | 134.71 (134.57–135.70) ms | 0.0 → 0.0 |
| gzip tar 5,000 × 2 KiB | 37.80 (37.11–39.53) ms | **34.24** (33.91–34.58) ms | 0.0 → 0.0 |
| gzip tar 32 × 2 MiB | 115.72 (114.09–118.61) ms | 114.69 (114.00–117.01) ms | 0.0 → 0.0 |
| Zstd tar 5,000 × 2 KiB | 29.70 (28.46–30.37) ms | **25.59** (25.32–26.71) ms | 0.0 → 0.0 |
| Zstd tar 32 × 2 MiB | 108.11 (107.28–135.04) ms | 108.36 (107.50–165.80) ms | 127.1 → 127.2 |

Absolute `VmHWM` per load matched within 0.5 MiB except the repacked 5,000-member zip, whose before-load RSS
differs (43 → 85 MiB) with the process's earlier fixture work; its per-load growth is zero in both.

**Unsuccessful: `io::copy` into the hasher.** Its 8 KiB buffer is not zeroed, so small members got faster
(gzip tar 5,000 × 2 KiB 37.0 → 34.1 ms), but 2 MiB members slowed: repacked zip 134.5 → 156.0 ms and gzip tar
114.3 → 144.6 ms (three pairs). The reused 64 KiB buffer keeps the first gain without the second.

**Found and fixed during measurement: both archives read first.** The first candidate read both Sides before
listing either, also for tars, which held two archives at once: peak growth for the stored-block Zstd tars rose
0 → 13 and 127 → 192 MiB (absolute `VmHWM` 79 → 90 and 206 → 269 MiB, four pairs). Only a zip pair now holds
both archives; every other pair lists one Side at a time, as before.

**Owner decisions, and a size threshold.** An unchanged member whose stored CRC-32 is wrong is no longer read in a
pair, so it no longer keeps the archive from opening as a folder (a changed one still does): accepted as is. Holding
both archives at once was bounded instead: two zips are paired only while each is at most `MAX_PAIRED_ZIP`
(64 MiB as stored); a larger pair is listed one archive at a time, decompressing every member, as 0.0.18–0.0.21 did.
A test lowers the limit to show the one-at-a-time path reads the unchanged member. `LENZ_ARCHIVE_LARGE_PROBE` v1,
two 200 MiB zips of 100 stored 2 MiB members differing in one, four alternating process pairs, median of per-process
medians (range):

| Large pair | Load | Peak growth per load | Absolute peak |
| --- | ---: | ---: | ---: |
| Paired, both held | 71.0 (63.5–78.0) ms | 398.9 MiB | 408.4 MiB |
| One at a time (over the limit) | 235.6 (232.2–242.2) ms | 199.1 MiB | 208.6 MiB |

Stored members make the one-at-a-time path's decompression a copy; deflated members of that size would take longer.
The `LENZ_ARCHIVE_PROBE` v2 cases (all under the limit), four alternating pairs with and without the threshold, stayed
within run-to-run spread: zip 4.30 → 4.11 and 7.01 → 7.40 ms, repacked zip 41.71 → 41.49 and 134.24 → 135.04 ms,
tars 33.98 → 33.85, 25.18 → 24.95, 113.91 → 114.50 and 104.92 → 105.82 ms, with overlapping ranges. Not tried:
keeping a hash of each member's stored bytes so a large pair needs only one archive at a time and decompresses only
changed members. Not covered: frontends (both call `ChangeSet::load`), nested archives, the `dist` profile and
native macOS. Raw samples, executables and their source commits are in ignored `perf-results/zip-compare/` and
`perf-results/zip-threshold/`.

## gpui v1.26.2 → v1.29.2 and the dependency refresh — 2026-11-20

`gpui`/`gpui_platform` move to Zed v1.29.2; the async-task, calloop and khronos-egl patches keep their revs. Zed
v1.29.2 also patches async-process, with a macOS-only addition (adopting a child by PID) that GPUI does not use, so
it is not mirrored. The vendored `gpui_linux` takes v1.29.2's files (power-mode monitoring, Wayland changes) with
the X11 Escape-compose patch reapplied unchanged: upstream's X11 input code did not change. The only API break was
`Keystroke::parse` taking a `'static` string, in one test. Release builds of the dependency refresh before and after
the upgrade, alternating on one machine, GUI on a private Xvfb display with software Vulkan:

| Workload | Before | After |
| --- | ---: | ---: |
| Diff first paint, small / 100k-line / 4K images / 100k merge (10 runs each) | 121 / 188.5 / 193 / 272.5 ms | 124 / 188 / 193.5 / 270 ms |
| Diff settled RSS, same cases | 202.4 / 263.6 / 560.5 / 326.8 MiB | 201.5 / 261.8 / 560.0 / 329.9 MiB |
| Diff 100k page scroll / find scroll, first damage (4 pairs) | 16.0 / 16.0 ms | 16.0 / 16.0 ms |
| Merge accept-ours / page scroll / next change (4 pairs) | 39.2 / 9.7 / 10.7 ms | 37.7 / 9.7 / 10.7 ms |
| Lenz Code editing: edit / undo / save (30 cycles, 3 pairs; one collector Xvfb failure rerun) | 3.26 / 2.27 / 13.36 ms | 2.75 / 2.21 / 13.38 ms |
| Lenz Code launch to readable, warm, window never focused (launch schema 1, 10 launches × 3 pairs) | 162.7–167.1 ms | 193.6–195.9 ms |
| **Lenz Code launch to readable, warm, focused on map (schema 2, main 7e2ceee against the branch, 10 × 4 pairs)** | **165.9–166.9 ms** (pooled 166.7) | **164.8–168.8 ms** (pooled 166.9) |
| Lenz Code launch, fresh cache, schema 2 | 164.7–166.8 ms | 164.7–166.9 ms |
| Lenz Code ten tabs settled RSS (schema 2) | 183.4–184.0 MiB | 184.3–185.1 MiB, one run 225.6 |
| Diff first paint small / 100k, schema-2 builds (20 runs each) | 124.5 / 189.5 ms | 123.5 / 186.5 ms |

**Measured regression explained by the harness: inactive-window frame pacing.** GPUI 1.26 held inactive windows to
about 30 fps only for frames driven by animation callbacks; 1.29's `FramePacer` paces every frame with demand,
including content invalidation, while the window is inactive. A window on a private Xvfb display with no window
manager never becomes active, so the frame that first shows the file waits up to 33 ms after the first frame. Warm
launches by hand: 125 → 157 ms; the same upgrade with `inactive_frame_interval: None` in Lenz Code's window
options: 126 ms; the upgrade with the old wgpu rev: 159 ms (wgpu ruled out). No X11 window manager is installed
here, so `code-launch-bench.py` schema 2 focuses each newly mapped window itself, as a window manager does (see the
benchmark guide). With that, main and the branch launch within noise of each other, so gpui 1.29 is accepted with
no product change. The interaction probe already focused its window, which is why it showed no change. One of ten
branch ten-tab runs settled at 225.6 MiB (RSS rose part-way and stayed); the other nine and all seven baseline runs
settled at 183–187 MiB, so it is unexplained and not reproduced. The Diff startup marker is the first frame and is
not paced.

The dependency refresh before it adds 644,208 bytes to the stripped `lenz` built alone (80,010,656 → 80,654,864);
tree-sitter-c-sharp 0.24 (C# 14) is left out, as its larger parse table would add another 2,042,896 bytes. After
the GPUI upgrade, stripped sizes with both executables built together: `lenz` 80,797,088 → 80,770,368 bytes, `lenz-code` 94,519,000 →
94,429,304. Keeping notify-rust at 4.18 (4.19 moved to zbus 6 beside accesskit's zbus 5) then takes them to
80,169,920 and 93,824,248 bytes.

Building main's `lenz-code` here failed after the branch's sqlparser 0.64 entered the Cargo registry:
`sqlparser_derive`'s `derive_dialect!` (0.6 and 0.7) reads the Dialect trait from the newest-named `sqlparser-*`
directory in the registry, not from the locked version. The baseline was built with a separate Cargo home holding
only main's locked crates. Not covered: Wayland, hardware GPUs, a window manager on the test display, native macOS, the TUIs
(no GPUI). Raw samples, executables and the profiles are in ignored `perf-results/gpui-1.29/`.

## Lenz Code Markdown preview layout — 2026-11-29

The GUI preview moved to the shared reading column (about 600 px at the default font size), wraps code lines and
table cells, and lays out Properties, callout titles and code boxes. A narrower column wraps a long document into
about twice the rows, and the old per-row wrapping (`flow`) reshaped the rest of a source line for every row, so its
cost grew with the square of a paragraph's rows. The page now wraps prose, code and cells with the single-pass wrapper
the documentation popups already used: each source line is shaped once, then only its row-sized pieces.

| Preview layout of the repository README (62,955 bytes), median of 12 launches | Rows | Median (range) |
|---|---:|---:|
| Before (full-width column), three runs | 455 | 77.3 ms (74.6–81.8); 76.7 ms (75.0–87.8); 76.8 ms (74.5–79.8) |
| **Kept: reading column, single-pass wrapping, wrapped cells (b136dcd)** | **979** | **72.7 ms (69.2–78.0)** |
| Single-pass wrapping before the last-row fix (each wrapped line's last word on a row of its own) | 1,101 | 73.1 ms (69.6–76.0) |
| Rejected: reading column with the per-row wrapping | 986 | 111.9 ms (108.0–116.8) |

Method: a `perf-probe` marker, `lenz-code: preview layout N ms, R rows`, timed around `preview::Layout::new` on the
background executor; release builds with the feature; an owned Xvfb display with software rendering; a fresh
configuration per launch; Ctrl+Shift+V once the reader was readable; two discarded launches before each 12. Raw
samples are in ignored `perf-results/md-preview/`. Not covered: the terminal previews' layout time (their rows are
cheaper: no shaping), memory, Lenz Diff's GUI rendered view (its tables now measure each cell's longest word and
shape wrapped cell lines; not timed), hardware GPUs and native macOS.

## Reading views: embedded fonts and the page layout — 2026-11-29

The Markdown reading views moved to embedded fonts (IBM Plex Sans, Literata), shared reading colours and, in Lenz
Code, a page with a title line, code headers, ruled tables and an outline rail.

| Lenz Code, median (range) | Before (a7b2624) | After (ad2618c) |
|---|---:|---:|
| Launch to readable, warm, 20 launches | 127.9 ms (p95 131.9) | 127.8 ms (p95 130.1) |
| Ten tabs settled RSS | 179.9 MiB | 180.1 MiB |
| First preview layout of the repository README (62,955 bytes), two alternating runs of 12 launches each | 71.3 and 71.9 ms (69.4–80.3), 979 rows | 82.9 and 83.8 ms (80.7–131.4), 802 rows |
| Key press to that layout's end, the same runs | 85.0 and 86.9 ms | 109.4 and 117.7 ms |
| A later layout in the same process (preview shown again), 4 launches each | 41.9–51.2 ms | 40.6–45.0 ms |
| RSS with that preview open, the same runs | 223.6 and 223.6 MiB | 220.0 and 220.1 MiB |

**Kept: fonts registered lazily, the chosen family only.** `add_fonts` runs when a reading view first needs its font,
never at startup, and only for the family in use; launch time and ten-tab memory did not move. Memory with a preview
open fell about 3 MiB against the system Noto Sans the old default resolved to here (with `reading_font = "Noto Sans"`
on the new build it was 235.5 MiB).

**Accepted by the maintainer (2026-11-29): the first preview a process opens.** Its layout takes about 12 ms
longer and the key press to its end 22–31 ms longer. A second layout in the same process is as fast as before, so the
cost is one-off per process and not the new layout's steady work. Its cause is not established: first use of the
embedded faces (registration on the UI thread, then loading them when first shaped) fits the one-off shape, but the
system font on the new build was slower still on its first layout (below). A per-block profile of the first layout put
46 of 83 ms in paragraphs and 28 of 45 ms in a later one; tables fell from 12 to 3.5 ms once shaped.

**Rejected as an explanation: the embedded font being slower to shape than the old one.** The new build with
`reading_font = "Noto Sans"` took 89.8 ms for its first layout, slower than with the embedded font.

**Tried, no measurable gain: registering one family instead of both.** First layout 82.4–83.8 ms against 83.0–84.0 ms
with both registered, within the runs' ranges; the table's "after" column is the one-family build. It is kept because the unused family's 1.3 MB is then never parsed.

Method as for the preview layout entry above (a `perf-probe` marker around the background `Layout::new`, an owned Xvfb
display, software rendering, a fresh configuration per launch, two discarded launches); the key-press time is
measured by the driver from the injected Ctrl+Shift+V to the marker, RSS two seconds later. The launch rows are
`scripts/code-launch-bench.py` on ten generated 2,000-line Rust files. Raw samples are in ignored
`perf-results/md-fonts/`. Not covered: hover and completion popups (they need a language server), Lenz Diff's
rendered view and PR conversations, the terminal previews, hardware GPUs, Wayland, native macOS (where the embedded
fonts' weights are matched by another text system and are unverified).

## Running Ruby tests: parse walk and run controls — 2026-12-02

Baseline: main `6c1de92`, with the branch's two probes copied in unchanged (test-only: `open_perf_ruby` and
`run_controls_perf`). Change: the branch at `44eacd6`. Normal release profiles, each tree with its own `target/`,
probes alternating baseline/change on one 4-CPU Linux container; medians of each run's samples.

| Workload | Baseline | Change |
| --- | ---: | ---: |
| Open RSpec text in an ordinary Ruby file, syntax ready, 56 KB / 1 MiB (100 trials × 3 pairs) | 25.7 / 495.2 ms | 25.97 / 488.9 ms (+0.9% / −1.3%) |
| Same text as `spec/*_spec.rb`, syntax ready (with the test walk) | 25.5 / 495.7 ms | 27.9 / 520.3 ms (+9.7% / +5.0%) |
| Text shown, ordinary / spec file, 56 KB | 0.426 / 0.398 ms | 0.426 / 0.435 ms |
| Desktop draw while scrolling, 3,002-line Ruby source, no controls (600 draws × 3 pairs) | 249.0 µs | 237.6 µs |
| Same, 3,002-line spec with a control on every test's line | 274.1 µs | 308.4 µs (+12.5%) |

- **Ordinary Ruby files:** no measurable change. Only test files (`*_spec.rb`, `*_test.rb`, `test_*.rb`, or under
  `spec/` or `test/`) pay for the walk, as designed. An earlier version of the open probe named its file `spec-56k.rb`
  outside a test folder, so it never ran the walk; its first comparison (+8% at 56 KB) was noise on identical paths.
  The probe now opens both kinds and asserts which lists tests.
- **Test files:** the walk adds 2–10% to syntax-ready time in the background parse, after the text is shown. The
  in-process A/B of the walk alone measured +2.6% / +2.4% (`perf-results/ruby-tests/detection-ab-names.log`).
  Spec text-shown varies too much across rounds (0.38–0.48 ms on both sides) to be sure of the difference;
  inconclusive.
- **Desktop frames with controls:** about +34 µs per draw (+12%) with ~15 controls in view, 0.2% of a 60 Hz frame.
  The core lookup covers only visible rows. **Unsuccessful:** shaping each distinct mark once per frame and painting
  it on every row was within noise of the current code (spec 344/322/318 against 557/279/306 µs; the ordinary file,
  identical in both, also moved by ~30 µs), so it was reverted.
- **Accepted (2026-12-03):** the maintainer agreed to the test-file parse and frame costs above as deliberate
  tradeoffs of the feature.
- **Not measured:** TUI draw cost with controls; TUI settled memory was bimodal on both sides earlier (44 vs 53
  MiB) and stays inconclusive; native macOS, Wayland, a hardware GPU.

Raw samples: ignored `perf-results/ruby-tests/` (`open-v2/`, `frames/`, `frames-shaped/`).

### Tidy-up: lighter run-control paths — 2026-12-03

Baseline: the branch at `1acec00`. Change: `38d81cb`, which removes per-frame allocations in the run-control lookup
(the file's results looked up once for all controls in view, controls matched to rows by binary search, one
per-line lookup for sticky lines), tests the terminal's top edge without laying out its tabs, builds the terminal's
four fonts once per paint, and reads the test report only when the Tests tab wakes, closes, restarts or fails to
start (and not at all when the file has not grown). Normal release profiles, each tree with its own `target/`, 10
alternating pairs of `run_controls_perf` (600 draws each) on one 4-CPU Linux container.

| Workload (median of each pair's median draw) | Baseline | Change |
| --- | ---: | ---: |
| Desktop draw scrolling a 3,002-line spec, a control on every test | 312.1 µs (min 288.8) | 308.4 µs (min 287.3) |
| Same, ordinary 3,002-line Ruby source | 230.1 µs (min 217.1) | 224.2 µs (min 212.3) |

- **Inconclusive, no regression:** both differences are inside the run-to-run spread (single pairs ranged
  290–520 µs on either side). The probe draws ~15 controls, where the removed lookups were small; the report-reading
  change does not show in this probe at all (it saves a file open and stat per terminal key or pointer move while
  a run is in progress).
- **Not measured:** TUI draws, terminal paint with a busy prompt, native macOS.

Raw samples: ignored `perf-results/ruby-tests/tidy/` (`base-N.log`, `change-N.log`).

## Hierarchy markers: gutter arrows from the symbol index — 2026-12-05

Baseline: the `feat/code-hierarchy-navigation` work before the markers (Go to Super and the relation index), with the
two probes copied in unchanged (test-only: `hierarchy_markers_perf` in the desktop tests, `hierarchy_markers_tui_perf`
in the terminal's). Change: the same tree with the markers. Normal release profiles, each tree with its own
`target/`, 5 alternating pairs of each probe (600 draws each) on one Linux machine. Workload: `lib/big.rb`, a
3,002-line class with 1,000 methods, in `Sub < Big < Base` (every method has ↑ and ↓), after the index has read the
project.

| Workload (median of each run's median draw) | Baseline | Change |
| --- | ---: | ---: |
| Desktop draw while scrolling | 139.3 µs (138.8–139.9) | 151.0 µs (150.8–152.4) (+8%) |
| Terminal draw while scrolling (160×48) | 219.3 µs (218.9–220.3) | 228.5 µs (227.2–231.0) (+4%) |
| Desktop open to first draw | 1.37 ms (1.31–1.81) | 1.65 ms (1.58–1.71) |
| Terminal open to first draw | 0.76 ms (0.74–0.78) | 1.07 ms (1.03–1.15) (+0.3 ms) |

- **Frames:** about +12 µs (desktop) and +9 µs (terminal) per draw with about 15 marked lines in view (every third
  line): the viewport's markers are a slice of the tab's sorted list (no index lookup per frame); the cost is painting
  two glyphs per marked row. The terminal's status text for the caret's line reads the index once per tab, line and
  marker list and is kept (the probe's caret is not on a marked line, so it is not in these numbers).
- **Opening:** about +0.3 ms. A tab's markers are read from the index when its text is shown and when indexing
  settles (each type's ancestors and descendants once, then a name lookup per method), on the UI thread. Files with
  fewer declarations pay less; files of languages without relations, nothing.
- **Accepted (2026-12-05):** the maintainer agreed to the frame and opening costs above as deliberate tradeoffs of the
  feature.
- **Not measured:** settled and peak memory (a tab holds 8 bytes per marked line); the refresh after each reindex
  with many tabs open; native macOS, Wayland, a hardware GPU.

Raw samples: ignored `perf-results/hierarchy-markers/` (`ab-gui.log`, `ab-tui.log`, `ab-config.txt`; earlier
baseline-only runs in `base-gui.log`, `base-tui.log`).

## Saved declaration index: kept across a mid-index close and across releases — 2026-12-05

Question: why does reopening a folder index it again? Measured through the real session (a release probe that
opens a folder and applies completions until the index settles, private cache, one Linux machine; raw samples in the
ignored `perf-results/index-cache/`). Workloads: this repository's sources (548 indexed files) and 281 crates copied
from a Cargo registry (5,123 indexed Rust files, 233 MiB).

| Open | 548 files | 5,123 files |
| --- | ---: | ---: |
| Cold (parses) | 2,540 ms | 7,511–7,549 ms |
| Reopen with the saved index | 38–40 ms | 248–269 ms |

- **Finding:** the saved index already makes a reopen 30–60 times faster; about half of the warm time is reading and
  hashing files (21 of 40 ms on 548 files, measured apart). Trusting file stamps to skip that was **not built**: it
  would save too little to trade content validation for.
- **Gap 1, fixed: nothing was saved until a pass settled.** Closed 6 s into the 5,123-file pass (3,903 files
  parsed), the next open took 7,510–7,588 ms, the same as cold. The cache is now also written every 5 s while a pass
  runs: the next open takes 2,662–2,775 ms (3 alternating pairs). Cost: one extra snapshot write per 5 s of
  indexing; the full cold open measured 7,557–7,604 ms against 7,511–7,549 ms (about +50 ms, +0.7%), the warm reopen
  252–257 ms against 248–269 ms.
- **Gap 2, fixed: every release discarded every saved index.** The cache key hashed the whole `Cargo.lock`, which
  holds the workspace's own version number; in four of the last seven releases those lines were the lock's only
  change and no other key input changed. The key now leaves out only that version on the workspace's own packages
  (every dependency's version and checksum, a vendored crate's version and the indexing sources still count).
  Checked with a real version bump: 11 lock lines changed, same key.
- **Gap 3, addressed in text only:** with **Reuse Saved Declaration Index** off, every open is a cold one; the
  indexing status now ends with "(saved index off)".
- **Not measured:** folders past the 32 MiB record limit, the limit of 8 saved folders, slow disks, native macOS.
- **Not tried:** parsing chunks in parallel (the cold open still runs one 32-file chunk at a time).

## Symbol indexing: two workers share each chunk — 2026-12-05

Baseline: the saved-index work above (one background job parsed each 32-file chunk, holding the cache lock for the
whole chunk). Change: the cache is locked only for its lookup and its insert, and two of the three workers take a
chunk's files one by one from a shared list; the third stays for visible work. Same probe, release, private cache,
5 interleaved rounds per variant on one Linux machine, all binaries from one compiler; raw samples in the ignored
`perf-results/index-cache/`.

| Open to a settled index | One worker | Two workers, shared list |
| --- | ---: | ---: |
| Cold, 5,123 Rust files | 7,751–8,425 ms (median 7,865) | 4,368–4,937 ms (median 4,441) |
| Cold, this repository's sources (548 files) | 2,528–3,590 ms (median 2,558) | 1,488–1,720 ms (median 1,524) |
| Reopen with the saved index, 5,123 files | 250–291 ms | 182–366 ms |
| Reopen with the saved index, 548 files | 36–42 ms | 26–29 ms |
| Peak RSS after the cold open, 5,123 files | 108–112 MiB | 106–108 MiB |
| Peak RSS after the cold open, 548 files | 58–59 MiB | 75–78 MiB |

- **Kept: the shared list**, about 1.7 times faster cold. The saved records are identical on both folders (same
  digest over content key and declarations, every round).
- **Tried and replaced: fixed halves.** Each worker got half of the chunk; one large file left the other worker idle
  until the chunk ended. In an earlier 5-round series it measured 5,545–5,629 ms and 1,745–1,828 ms where the shared
  list measured 4,379–4,490 ms and 1,492–1,540 ms (about 1.4 against 1.7 times faster).
- **Preserved:** a file opened once a second while the pass runs loaded in 0.3–2.1 ms before and 0.4–3.0 ms after
  (3 rounds); pinned to two CPU cores, 0.2–3.7 ms before and 0.4–3.4 ms after (3 rounds).
- **Cost:** peak RSS after the cold open of the 548-file folder rose by 17–19 MiB (two parsers at once; that folder
  has very large files). Accepted by the maintainer (2026-12-05) as a deliberate tradeoff.
- **Noise:** part of an earlier series ran during a system package upgrade and is not used above; its one 7,692 ms
  cold open is unexplained.
- **Not measured:** the desktop and terminal apps themselves (frames while indexing), time to syntax colours for a
  file opened while indexing (the probe times its load), a slow disk, native macOS.
- **Not tried:** a third worker, a dedicated pool sized to the machine, larger chunks.

## Lenz SQL notebooks: idle cost and Lenz Code preserved — 2026-12-07

Baseline: the Lenz SQL app shell (empty window, no notebooks), whose Lenz Code equals the ticket before it. Change:
SQLite notebooks with a hosted Lenz Code editor in the focused cell, plus shared popup painters and a wheel for
hosted panes in Lenz Code. Release builds of both, one Linux machine; 3 rotated rounds for Lenz Code, 3 runs of
10 s each for idle (after 3 s settling, private display or owned terminal). Raw samples in the ignored
`perf-results/lenz-sql-03/`.

| Measure | Before | After |
| --- | ---: | ---: |
| Lenz SQL desktop idle, CPU per 10 s | 0.01–0.02 s | 0.02 s (with a notebook, too) |
| Lenz SQL desktop idle, wakeups per second | 66.5–66.6 | 66.7–67.0 |
| Lenz SQL terminal idle, wakeups per second / bytes written per 10 s | 0 / 0 | 0.4 / 0 (one run; 50 bytes before the fix) |
| Lenz Code launch to readable, median of 20 | 154.5–156.5 ms | 156.4–162.7 ms |
| Lenz Code ten tabs, settled RSS | 213.2–214.1 MiB | 213.0–214.1 MiB |
| Lenz Code terminal, first content / input median | 12.0–12.8 / 0.56–0.85 ms | 12.8–13.0 / 0.62–1.02 ms |
| Lenz Code editor, edit / save median | 15.9 / 6.9–13.4 ms | 15.9 / 13.3–13.4 ms |
| Lenz Code editor, RSS sample median | 204–210 MiB | 209–217 MiB |

- **Fixed: terminal redraws while idle.** The hosted editor's 5 s tick woke the terminal app, which redrew the
  screen each time (50 bytes per 10 s). It now draws only when something changed; the tick's own wakeups remain,
  as in Lenz Code's terminal app.
- **Caret blink: not measured.** The caret blinks (two repaints a second) only while the window is active and the
  cell's editor has focus; the private display had no window manager, so the window was never active. The idle
  rise of about 0.3 wakeups a second matches Lenz Code's 5 s tick instead.
- **Inconclusive:** Lenz Code's launch was 2–7 ms slower in two of three rounds, and the editor workload's RSS
  3–7 MiB higher with wide spread. Nothing changed runs at launch; further rounds were stopped before they
  settled it. The demo app was open on the desktop during these rounds.
- **Not measured:** notebook workloads (run, fetch, scroll of large results), memory of a long session, native macOS.

## Lenz SQL charts and dashboards — 2026-12-29

Before: `9780aab`, where Lenz SQL draws lines, bars, scatter charts and histograms and has no dashboards. After: eleven kinds of
chart, saved charts, dashboards and the agent. One Linux machine (4 cores, no graphics card), release builds, old and new taking
turns. Raw samples, probes and checksums are in the ignored `perf-results/sql-charts/`, `sql-dashboards/` and `sql-release/`.

**One chart of 50,000 rows, repainted as the pointer moves** (`chart_paint_bench`, 21 frames, medians of 3 runs; a test window, so
without what the graphics card adds):

| Chart | Before | After |
| --- | ---: | ---: |
| Scatter | 31.7–32.1 ms | 0.9 ms |
| Line | 34.2–34.4 ms | 10.6–10.9 ms |
| Area | none | 15.7–15.9 ms (43.9–56.3 ms at first) |
| Bar, 1,000 places | 0.8–1.3 ms | 1.0–1.1 ms |
| Histogram | 0.7 ms | 0.8 ms |
| The other seven kinds | none | 0.7–0.9 ms |

**A dashboard of 20 charts of 10,000 rows** (`dashboard_bench`, mixed kinds, 41 frames, 3 runs):

| | Window 1440 × 900, first | Now | Terminal 160 × 50 |
| --- | ---: | ---: | ---: |
| Point, median / worst | 16.1–16.4 / 23.8 ms | 4.4–4.8 / 6.4 ms | 2.0–2.1 / 3.4 ms |
| Scroll, median / worst | 24.6–26.8 / 31.0 ms | 4.7–4.9 / 9.0 ms | 3.3–3.6 / 4.7 ms |
| Pick a series, median / worst | 25.6–26.3 / 28.3 ms | 24.9–26.7 / 46.2 ms | 22.4–23.7 / 25.2 ms |

- **Kept: many points as one picture** (`sql-gui/src/dots.rs`). A scatter chart of 10,000 points took 12 ms of every frame. From
  500 points on they are drawn once at the screen's pixels and painted as an image until the chart, its size or its colours
  change. Drawing it takes about 1 ms for 10,000 points, once.
- **Kept: a line without what no pixel shows.** Of the points in one column of pixels the first, lowest, highest and last stay.
- **Tried and dropped: the points in one layer**, so GPUI finds no order for each. It saved about 1 ms of 16.
- **Not changed: a pick** groups the rows of every other chart again, once for each click, and takes up to three frames.
- **Cost: bars and histograms repaint 0.1–0.2 ms slower**, with more controls in the side bar beside them.

**Memory of a dashboard opened, moved over, scrolled and closed again** (the window on a private display, 30 cycles in about 6
minutes). Open it adds about 52 MiB. At first nothing came back when it closed, and the program's own memory rose from 99 to 115 MiB
in 20 cycles: not a leak (live blocks 59.35 MB after 1 cycle, 59.41 MB after 12), but freed blocks that glibc keeps for each thread
that read. **Kept:** the rows are dropped on a thread that then calls `malloc_trim`. Closed, the program's own memory is 52 MiB after the
first cycle and 63 MiB after 30 (48 before any), with 59.7 and 59.8 MB live after 1 and 25. The rest is fragments; whether it
stops rising after more than 30 cycles was not measured.

**Start-up, first result and idle** (5 rounds each, a console of one statement with 500 rows):

| | Terminal before | after | Window before | after |
| --- | ---: | ---: | ---: | ---: |
| First content / readable | 9.6–17.0 ms | 10.5–16.3 ms | 481–570 ms | 492–532 ms |
| F9 to the result | 1.9–2.5 ms | 2.1–2.9 ms | not measured | not measured |
| RSS with the result | 45.5–46.5 MiB | 47.6–48.0 MiB | 219.5–220.8 MiB | 221.6–222.3 MiB |
| of it, the program's own | 4.1–4.2 MiB | 4.3–4.4 MiB | 48.3–48.5 MiB | 48.6–49.0 MiB |
| Idle, CPU ticks in 10 s | 0 | 0 | 2–4 | 2–4 |

Of the 1.7 MiB more, 0.2–0.4 MiB is the program's own; the rest is pages of a larger executable, which processes share. Stripped,
`lenz-sql` grew by 1.6 MB to 122.7 MB and `lenz-sql-tui` by 1.9 MB to 92.7 MB.

- **Not measured:** what a real graphics card adds, dashboards on a slow server, the terminal's memory over many cycles, native
  macOS and Windows.

## Lenz SQL query plans — 2026-12-29

A plan of 1,999 steps (500 branches of a `UNION ALL`, three tables in each, on SQLite; the most steps a plan keeps is 2,000) in the
release build, without a graphics card: median of 60 frames, the range over the rounds (5 for the window and the terminal, 2 for
the notes). Run with `plan_bench` in `sql-gui` and `sql-tui`.

| | Window 1440 × 900 | Terminal 160 × 50 |
| --- | ---: | ---: |
| Explain Plan to the drawn tab | 114–127 ms | 118–132 ms |
| Caret in the SQL, no plan | 1.6–1.8 ms | 0.9–1.0 ms |
| Caret in the SQL, its plan shown | 2.5–2.6 ms | 0.7 ms |
| Down the steps, or a page of them | 2.6–2.7 ms | 0.7–0.8 ms |
| Typing below the statement, no plan | 9.6–11.0 ms | 6.7–7.9 ms |
| Typing below it, its plan shown | 11.8–13.6 ms | 6.6–8.0 ms |
| Caret, a note on each of 999 lines (none: 1.5 ms) | 1.5–1.7 ms | not measured |

- **Cost: a shown plan adds about 1 ms to a frame of the window** (its table is drawn) and 2–3 ms to a typed character.
- **The answer is read and placed on a thread**; the frame only takes the rows. Finding the statement again after an edit is
  one search, once for each version of the text.
- **Limit: places are matched for a bounded number of reads of one table**, since that takes the cube of their number. The plan
  above has more, so its lines got no notes; each step says that it fits two places.
- **Memory:** 100 plans opened and closed in the terminal app's test left its own memory at 42 MB, as after 10.
- **Tried and dropped: asking DuckDB for its plan as rows.** Its CLI prints an EXPLAIN as it is, so the JSON is read raw.
- **Correctness beside it:** of 41,467 reads in a generated corpus on PostgreSQL and DuckDB 36,043 were marked, none wrongly; about 58%
  of SQLite's steps are marked, as its plan says little of each.
- **Startup is unchanged**, against the version before plans (`b8f391d`; stripped release builds, a connected SQLite console, warm
  caches, private Xvfb with lavapipe and a 120 × 36 PTY, the two launched in turn after 3 warm-ups). Medians of each round:

  | | Before | After |
  | --- | ---: | ---: |
  | Window, first paint (2 rounds of 20 pairs) | 111.6, 113.9 ms | 113.2, 114.3 ms |
  | Window, console text shown | 200.9, 208.5 ms | 205.3, 204.5 ms |
  | Terminal, first frame (20, 40 and 40 pairs) | 7.8, 8.2, 8.9 ms | 8.0, 8.2, 8.3 ms |
  | Terminal, console text shown | 11.3, 12.4, 12.5 ms | 11.9, 12.2, 12.0 ms |

  The terminal's first round had its text 0.8 ms later (95% interval of the paired median 0.1 to 1.3). The next two did not (+0.2 and
  −0.3), and one program against its own copy differed by 1.1 ms, so that is noise.
- **Memory after launch:** the window's own is the same (38.8–38.9 MiB) and the terminal's grew by about 0.05 MiB, to 4.3 MiB. RSS reads
  about 1 MiB higher in both, in pages of the executable: `lenz-sql` grew by 2.0 MB to 125.5 MB, `lenz-sql-tui` by 2.2 MB to 95.5 MB.
- **Not measured:** a graphics card, startup with fresh caches, plans on a slow server, Redshift, native macOS.

## Lenz SQL schema diagram — 2026-12-30

The diagram placed by foreign keys, with zoom, dragging and a find, in place of boxes in a grid. Release build, window 1440 × 900,
without a graphics card, SQLite; medians of 41 frames in one round. Run with `diagram_bench` in `sql-gui` and `layout_bench` in `sql-core`.

| | 60 tables, 85 references | 300 tables, 378 references |
| --- | ---: | ---: |
| Schema Diagram to the first drawn frame | 11 ms | 24 ms |
| Pointer moving, all in view | 1.2 ms | 1.6 ms |
| Pointer moving, at 100% | 0.7 ms | 0.9 ms |
| Wheel scrolling, at 100% | 0.2 ms | 0.4 ms |
| Pointer moving, every column shown, all in view | 0.8 ms | 1.9 ms |
| Arrange Tables | 0.8 ms | 1.9 ms |
| Show / Hide All Tables' Columns | 0.9 ms | 2.2 ms |

- **Placing the tables** takes 0.3 ms for 300, 1.2 ms for 1,000 and 3.4–4.0 ms for 3,000, so it stays on the frame. The diagram reads
  300 at most, since each table is described on its own.
- **Only what the canvas shows is painted**, and links of one colour and width are one path.
- **Startup is unchanged** against 0.0.38 (its published programs; the change built here with the same profile; a connected SQLite
  console, warm caches, private Xvfb and a 120 × 36 PTY, launched in turn after 3 warm-ups). One round of 20 pairs for the window: text
  shown at 180.6 ms before and 173.6 ms after, standard deviation 17 ms. One of 40 for the terminal: 5.3 and 5.5 ms, deviation 0.3 ms.
- **Memory after launch** is 0.7 MiB higher in the window (private, 164.8 to 165.6 MiB) and 0.5 MiB in the terminal (39.7 to 40.3 MiB),
  the executable's own pages counted. The programs grew by 1.3 MB and 1.0 MB.
- **Not measured:** the old diagram's frames, memory while a large diagram is open, reading many tables from a server, PostgreSQL,
  Redshift, DuckDB, a graphics card, native macOS and Windows.
