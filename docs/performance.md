# Performance

Lenz aims to keep both frontends fast to open, responsive while you work, and small in memory. Changes to performance-sensitive paths are measured against a saved baseline on the same machine; a regression is fixed or recorded under [accepted costs](#accepted-costs).

This page summarizes the current results. The [benchmark guide](benchmarking.md) explains how to run the suite, and the [optimization notebook](optimization-notebook.md) records the experiments behind them.

The [2026-10-21 release validation](release-validation.md) records the latest
full Linux suite and fresh paired Diff/Reader comparisons. Historical tables
below retain their original workloads and measurement endpoints.

## Dependency refresh (2026-10-18)

The direct-dependency audit checked 64 registry crates and the two GPUI git
dependencies. The refresh updates every outdated direct dependency found by that
audit and resolves compatible transitive updates; older transitive versions remain
where upstream requirements need them. The lockfile contains 783 package entries,
down from 821.

| Dependency | Before | After |
|---|---|---|
| GPUI and GPUI platform | Zed v1.22.0 | Zed v1.24.2 |
| base64 | 0.22.1 | 0.23.1 |
| gix-imara-diff | 0.3.0 | 0.3.1 |
| insta | 1.48.0 | 1.49.0 |
| libc | 0.2.189 | 0.2.191 |
| lzma-rust2 | 0.21.0 | 0.23.0 |
| objc2 | 0.6.4 | 0.6.5 |
| resvg | 0.46.0 | 0.48.1 |
| serde_json | 1.0.151 | 1.0.154 |
| toml | 0.8.23 | 1.1.8+spec-1.1.0 |
| tree-sitter | 0.27.0 | 0.27.1 |
| tree-sitter-php | 0.24.2 | 0.25.1 |
| x11rb | 0.13.2 | 0.14.0 |
| zip | 9.0.2 | 9.0.5 |

Three compatibility checks caught real breaks before acceptance. TOML's value
parser no longer reads whole documents, so the shared theme loader now uses
`toml::from_str`. Updating resvg separated it from GPUI's renderer dependency;
both GUI adapters explicitly enable embedded raster images rather than relying
on feature unification. XZ fixture generation explicitly enables the new
encoder feature in dev-dependencies only. Existing tests first reproduced the
theme and SVG failures, then passed after the fixes. Standalone TUI builds still
exclude GPUI and production builds exclude test instrumentation.

Raw audit responses are in `target/dependency-check-2026-10-18/`; build, regression
and runtime evidence is in `target/perf/dependency-upgrade/` (ignored local
artifacts). The baseline is clean commit `3023e69`; both sides use Rust 1.99.1 on
the same Linux system after its toolchain update. The full suite uses private
Xvfb/lavapipe, one measured run after warmup, and 15-second model stress. Reader
checks use isolated settings, disposable files, real GUI input and owned PTYs.

The complete local CI gate passed: clippy, panic checks, workspace tests,
serial memory tests, actual Diff and Reader GUI adapter tests, TUI parity checks,
collector tests, separate TUI release builds and the production Diff GUI build.
The production Reader GUI was rebuilt separately. Real-input Reader checks passed
in Darcula and GitHub Light, covering Recent filtering/scrolling, arrow-key caret
movement, exact copied bytes and narrow/1×1 layouts. All 20 GUI and 15 TUI fixture
hashes stayed unchanged, and both terminal sessions restored their terminal modes.
The GUI popup exercise ran 15.36 seconds/34 cycles (178.656–178.664 MiB RSS);
the TUI exercise ran 15.11 seconds/74 cycles (9.777–9.844 MiB). These are
correctness/resource checks, not paired timing comparisons.

Both full performance runs passed all 75 cases and collected the same 394
metrics, with no skipped cases. They include shared diff/merge, syntax and image
workloads, actual terminal workflows, GUI startup with warm/fresh app caches,
GUI input and text/image browsing. One measured full run is a screening pass;
large deltas require adjacent alternating repeats before interpreting them.

Selected full-suite screening medians:

| Workload | Before | After |
|---|---:|---:|
| Generated 100k-line word diff | 34.64 ms | 34.24 ms |
| 100k-line merge | 61.23 ms | 62.56 ms |
| Syntax parse | 337.78 ms | 282.45 ms |
| Small GUI first paint | 117 ms | 118 ms |
| Generated 100k-line GUI first paint | 180 ms | 182 ms |
| Generated 100k-line GUI settled RSS | 255.5 MiB | 256.4 MiB |
| Generated 100k-line TUI first content | 19.51 ms | 21.72 ms |
| Generated 100k-line TUI settled RSS | 53.75 MiB | 53.55 MiB |
| Image browsing kernel high-water RSS | 700.1 MiB | 700.7 MiB |
| Image browsing idle RSS | 563.9 MiB | 564.4 MiB |

The Reader's 100k-line plaintext comparison uses seven alternating GUI pairs
after one warmup pair and ten alternating TUI pairs, with language servers
disabled. GUI startup ends when the collector receives a non-uniform client
image; input ends at a changed image. TUI endpoints are received PTY bytes.
These differ from the historical Reader content-frame startup figures.

| Reader measurement | Before | After |
|---|---:|---:|
| GUI first client image | 163.57 ms | 163.75 ms |
| GUI menu feedback | 23.05 ms | 19.87 ms |
| GUI sampled RSS | 173.66 MiB | 174.59 MiB |
| TUI first content | 7.695 ms | 7.981 ms |
| TUI arrow feedback | 0.440 ms | 0.451 ms |
| TUI sampled RSS | 13.648 MiB | 13.680 MiB |

Paired Reader raw samples, per-trial terminal streams, executable hashes and
15-second popup exercises are in `paired-gui.json` and `paired-tui.json` beneath
the evidence directory. GUI menu stress completed 193/192 cycles in
15.02/15.03 seconds; final-quarter RSS was flat in both builds.

Three adjacent alternating pairs used the exact retained full-suite binaries to
investigate screening outliers. Fresh-app-cache merge first paint measured
313→303 ms rather than the screening run's 297→372 ms; small GUI first paint
measured 113→110 ms and RSS 186.9→186.8 MiB. Merge Accept Both feedback measured
3.27→4.33 ms and its undo 4.42→5.38 ms, smaller than the original roughly 5 ms
deltas. TUI input measured 0.398→0.415 ms; resize measured 0.193→0.421 ms with
candidate process medians ranging 0.223–0.798 ms. These are feedback endpoints
with scheduling/rendering variation, not isolated component costs.

The Reader's initial roughly 1 MiB RSS increase did not repeat in a warmed
attribution pair: 176.19→175.91 MiB, comprising anonymous 55.52→55.25 MiB,
file-backed 95.617→95.609 MiB and shared 25.051 MiB in both builds. The first
cold-cache sample and warmup are retained separately. Mixed model stress ran
15.03/15.08 seconds; final-quarter RSS growth was zero in both builds, with
sampled resident peaks 310.96/311.07 MiB. Paired Reader TUI popup stress completed
182 cycles per build in 15.01/15.02 seconds, with sampled ranges
13.723–13.742/13.902–13.957 MiB.

The image component microbenchmark did reproduce a slowdown: pooled 4K blend
median 34.12→41.20 ms across three alternating pairs. The blend source and image
dependency version are unchanged. Retained disassembly shows different compiler
inlining/register layouts in the test executables and the opposite layout
change in the shipping GUI. This does not establish the timing mechanism, and
the slower component result remains part of the evidence.

Three further alternating production GUI image pairs all passed the unchanged
collector's correctness checks. Onion feedback measured 93.32→79.21 ms;
opacity up/down measured 94.13→81.57/91.39→79.36 ms (12 samples per build for
each opacity direction). The candidate was faster in every pair. Blending runs
synchronously on the UI thread before the frame, so this exercises the shipping
path that the component test approximates. Settled RSS measured
832.9→831.4 MiB, kernel high-water RSS 949.2→948.9 MiB and idle RSS
567.0→565.6 MiB. The blend implementation is retained unchanged: no shipping
slowdown was reproduced, and changing it merely to repair test-executable
codegen would not establish a product improvement. Raw commands, identities and
samples are in `production-image-pairs/`; assembly observations,
`focused-repeats/` and `reader-rss-attribution.json` are retained alongside them.

Native macOS/Windows, hardware GPU allocations, physical display latency and
long-session leak behavior remain unverified. The short stress runs establish
bounded observations only. The optional repository-wide formatting check also
reports extensive unchanged formatting drift; unrelated files were not reformatted.

## GUI and TUI on Linux

Release builds on a Linux desktop. The GUI runs on a private Xvfb display with software presentation, the TUI in a 120×36 pseudo-terminal. Values are medians of three warm launches.

### Opening

| Workload | GUI first paint | TUI first content | GUI RSS | TUI RSS |
|---|---:|---:|---:|---:|
| Small text pair | 95 ms | 6.7 ms | 185 MiB | 9.1 MiB |
| Generated 100k-line pair | 158 ms | 27 ms | 237 MiB | 53 MiB |
| Unrelated 100k-line pair | 232 ms | 27 ms | 247 MiB | 54 MiB |
| Two 4096×4096 PNGs | 177 ms | 64 ms | 704 MiB | 138 MiB |
| 100k-line three-way merge | 266 ms | 169 ms | 288 MiB | 96 MiB |
| Repository log, 500 commits | 114 ms | 14 ms | 186 MiB | 9.9 MiB |
| 1,000 small changed files | 102 ms | 11 ms | 186 MiB | 10 MiB |

Repeated file switching (1,100–4,400 switches) showed no memory growth in either frontend.

### Working

| Operation | GUI | TUI |
|---|---:|---:|
| Page Down in a 100k-line diff | 15.7 ms | 0.58 ms |
| Page Down in a 100k-line merge | 15.9 ms | 0.89 ms |
| Move through the repository log | 16.0 ms | 0.25 ms |
| Open About | 13.0 ms | 2.0 ms |

### Reading the numbers

- **What is timed.** GUI first paint is the first paint callback; it follows load and line diff. TUI first content is when text from the opened comparison reaches the PTY; the TUI draws a loading frame earlier, at 2–5 ms. Interaction times are first feedback after the key: the GUI's first X damage, the TUI's first PTY byte. None of these is a completed action or a photon on a physical display.
- **Work continues after first content.** Syntax highlighting completes in the background: in the TUI, output from the 100k-line pair settles after about 0.5 s and from the merge after about 0.9 s; small inputs settle within a few milliseconds.
- **GUI feedback spread.** Many GUI navigation samples cluster at 15–17 ms, while merge accepts and file loads measure 4–8 ms; the cause of the clustering is not isolated.
- **Memory.** RSS is process residency three seconds after the first frame, not GPU memory. The GUI's ~185 MiB floor is the windowing and rendering stack on this software display; the TUI's is ~9 MiB. On large inputs both hold the same documents.
- **One machine.** These are results from one machine on a software-rendered display; hardware-rendered windows will differ.

### Shared core

Both frontends call the same engine and models. Component medians without rendering:

| Component | Median |
|---|---:|
| Generated 100k-line word diff | 40 ms |
| Unrelated 100k-line word diff | 182 ms |
| 100k-line three-way merge | 72 ms |
| Find in 100k lines | 4–8 ms |
| 4K image blend | 32 ms |
| Layout of one million commits | 315 ms |

## macOS

Measured on 2026-10-11 with the current build on macOS 27.0, Apple M2 (8 logical CPUs, 16 GiB RAM), native windows, five alternating pairs per case against the previous build. Memory is the physical footprint (`proc_pid_rusage`, what Activity Monitor shows) three seconds after first paint or first frame; the `ps` resident size the earlier Mac reports used counts freed pages libmalloc keeps reusable and read about twice these figures (see the [benchmark guide](benchmarking.md#linux-and-macos)).

| Workload | GUI first paint | GUI memory | TUI first content | TUI memory |
| --- | ---: | ---: | ---: | ---: |
| Small text comparison | 231 ms | 90 MiB | 52 ms | 3.6 MiB |
| Generated 100k-line comparison | 294 ms | 143 MiB | 64 ms | 56 MiB |
| Unrelated 100k-line comparison | 348 ms | 152 MiB | 67 ms | 67 MiB |
| Two 4096×4096 PNGs | 319 ms | 459 MiB | 93 ms | 133 MiB |
| 100k-line three-way merge | 401 ms | 194 MiB | 198 ms | 92 MiB |

The 100k-line text cases dropped from 209, 223 and 411 MiB (GUI) and 122, 134 and 321 MiB (TUI) when the per-parse syntax arena started returning tree-sitter's memory whole instead of leaving it to libmalloc; timings did not move beyond noise. Since then, blocks of 1 MiB and up are mapped directly and unmapped on free (with at most 16 MiB kept for same-size reuse), instead of staying in libmalloc's large cache until memory pressure: the unrelated pair fell from 95 to 67 MiB (TUI) and 180 to 152 MiB (GUI), and four closed 4K image views from 518 to 6 MiB, for about 5.6 ms (+16%) on a 100k-line merge accept/undo/redo sequence, 7 ms (+4.6%) on opening that merge, and about 1–1.7 ms on closing a 4K view. The images row is the open comparison itself. The TUI's first content on this machine includes about 20 ms per git process (three run inside a repository); the GUI's first paint is window creation plus Metal setup. Peaks are unchanged: a 100k-line side still needs about 90 MiB of parse tree while it is being highlighted, and the three-way merge parses three sides at once.

The [optimization notebook](optimization-notebook.md#2026-10-11-macos-memory-what-ps-counted-what-libmalloc-keeps-and-the-syntax-arena) has the breakdown, the rejected allocator experiments and the raw-sample locations. Of the earlier Mac run's two findings, the native merge startup case now passes a common base, and cancelling `git mergetool` no longer stages unresolved conflict markers with `trustExitCode=true`: AppKit had been ending every quit with exit code 0 (fixed and checked on 2026-10-11, see the notebook).

From the earlier `f361ada` run (three warm launches, before the memory changes): in the TUI, Page Down in the 100k-line diff gives first feedback in 2.1 ms (merge 3.0 ms) and moving through the log in 0.27 ms; a 100k-line frame renders in 0.25 ms. Shared-core medians: generated 100k-line word diff 38.6 ms, unrelated 153 ms, 100k-line merge 70.7 ms, find in 100k lines 4.4–7.7 ms, 4K blend 26.2 ms, layout of one million commits 339 ms. The 10-second mixed stress run peaked at 308 MiB with no growth over its second half; the 15-minute stress profile was not run on macOS.

Known macOS costs in 0.0.1:

- **Large text documents still use somewhat more memory than on Linux** (TUI unrelated 100k pair 67 vs 53 MiB), mostly small-block fragmentation in libmalloc. The earlier "about 5×" was largely the `ps` resident size counting freed pages; the footprint figures above replace it.
- **Each git process costs about 20 ms** (accepted for 0.0.1), against about 1.5 ms on Linux. TUI comparisons start git before their first frame (25 ms on macOS); workflows that run several git commands are 5–17× slower than on Linux (opening the repository view: 211 vs 24 ms).
- Automated GUI input and frame timing are Linux-only (XTest/XDamage); GUI interaction on macOS relies on the manual [release checklist](release-checklist.md).

The Linux and macOS results come from different hardware and rendering setups and are not a like-for-like platform comparison.

## Release-preparation run (2026-10-10)

A full-profile suite run passed all 132 cases (391 metrics) with correctness, timeout and memory-growth checks. Its timings are **not comparable** with the tables above: background load used about a third of a CPU core throughout, and unchanged code slowed together (4K blend 25.5 → 34.5 ms, startup CPU time +25–55 % on every fixture). The tables therefore keep their earlier measurements.

Two deltas were larger than that background drag. Both were rechecked on 2026-10-11 with the machine idle, pairing the release build with the `7a29bfa` build:

- GUI find first damage on the 100k-line pair (15 → 59 ms) came from the workload, not the code. Version 3 of the diff scenario pressed `s` three times, which once returned to Shared but, with the fourth Scroll Mode, ended in Independent. With a full cycle both builds measure 17–18 ms (find-e) and 14 ms (find-scroll). Workload version 4 fixes the scenario. In Independent mode the same steps take about 46 ms on Xvfb, almost all of it in the llvmpipe software rasterizer rather than in Lenz; physical-GPU cost is unmeasured.
- TUI tab close readiness (1.1 → 5.2 ms) was background load: both builds measure 0.8–1.0 ms idle.

A second full-profile run on 2026-10-11 (workload version 4, machine idle, `f68953a`) passed with the GUI adapter tests, every registered workflow and the native user flows. Against the 2026-10-08 run, warm GUI first paint was within 0–7 ms on every fixture except the oversized prompt (107 → 119 ms); 4K image memory fell about 18 %. Flagged deltas in 4K onion/opacity/difference first damage and TUI repository refresh did not reproduce in paired runs against `7a29bfa`: both builds alternate between about 60 and 95 ms on those image steps.

## Accepted costs

A measured regression is kept only when it buys something worth the cost and the maintainer agrees. The current ones:

| Change | Accepted cost |
|---|---|
| Parallel syntax parsing | Peak memory while parsing: TUI 100k-line merge 271→642 MiB, pair 155→266 MiB; settled residency +2–22 MiB. Soak runs show no monotonic growth |
| Security and reliability hardening | About 1.4 MiB GUI / 1 MiB TUI startup residency, mostly executable pages |
| Markdown Preview | About 2.6 MiB GUI and 1.74–1.76 MiB TUI startup residency, mostly executable and file pages |
| Horizontal text scrolling | GUI startup median 189→195 ms and 240.6→242.1 MiB RSS, mostly file-backed residency |
| PR details | Terminal popup opening 1.550→1.906 ms; PR settled RSS 9.914→10.117 MiB |
| Shared themes | Resize feedback about 0.11 ms slower and focus feedback 0.1–0.25 ms slower |
| TUI About logo sent as an image | About 0.3 ms slower to open and 0.6 MiB more process RSS |

## Measurements by feature and release

Each entry keeps the fixtures and endpoints of its own report.

The [Code branch-picker audit](research/code-branch-picker-audit.md) measures
usable cached choices at **20.635 → 1.407 ms** on 1,000 generated branches and
three worktrees. Its first PTY frame takes **0.727 → 1.354 ms**, now containing
choices instead of a loading placeholder. Six editor pairs retain a small TUI
key-feedback tendency of about **0.04 ms**; the user accepted this measured
tradeoff on 2026-11-10.
The report includes the passing full gate/native replays, normal release builds,
repeated samples, a reverted cache-layout experiment and native-platform limits.

The [0.0.14 validation](research/release-0.0.14-validation.md) passes the fresh
combined-tree gate and full suite: **133 cases, 394 metrics, no skipped workloads**.
Three alternating normal-release pairs measured large-comparison view construction
at **3.96 → 2.16 ms** after reducing allocations. Five startup and six frontend
interaction pairs found overlapping Find-scroll and resize ranges; those endpoints
remain inconclusive. The baseline already includes PRs 49–52, rather than pristine
0.0.13. The report records actual stress duration, memory, retained failures and
native-platform limits.

Archive editing checks on Linux listed a 5,000-file ZIP in **3.32 ms** and gzip/Zstd TARs in
**17.10 / 16.55 ms**; replacing two small members alongside 8 MiB of untouched payload took
**22.35 / 125.21 / 140.50 ms**. These are completed codec operations, excluding disk writes and
frontend painting. A 21-second rewrite/cache stress checked 170 cycles. Ordinary startup and input
repeats found no consistent latency regression; terminal search used about 0.6 MiB more RSS, mostly
file-backed pages. See the [archive and recovery checks](optimization-notebook.md#archive-editing-and-recovery-checks-2026-11-09)
for fixtures, memory, repeat results and limits.

The [integrated-editor Linux validation](research/code-integrated-editor-linux-validation.md)
records a fresh complete CI pass, 62 available-provider checks, native SQL/X11/PTY safety and the
completed Linux measurement campaign. Final 180-second Lenz Code PTY settled RSS was **45.70→40.00 MiB**;
ordinary GUI editing repeats measured **162.69→207.71 MiB** settled RSS. Cached operations and
other memory/throughput costs are detailed in the report. **The single cost decision remains pending**;
this is not complete native release acceptance. Editing on macOS (window and terminal) is enabled from 0.0.8.

The [earlier Linux validation on 2026-10-21](release-validation.md) passed the
full suite: **133 cases, 394 metrics**, plus ten live language-server lifecycle
checks. Fresh paired runs measured Lenz Code wheel feedback at **26.00→26.01 ms**
and Rails recovery after lost watcher events at **6.79→0.95 seconds**. The report
records startup, memory, stress, collector corrections and remaining native macOS
checks. The measurements below retain their original fixtures and endpoints.

### Lenz SQL

On Linux (private display, 200,000-row table), the terminal app shows a SQLite statement's first page **2.1–2.5 ms**
after F9 (DuckDB through its CLI 7.9–8.8 ms, a local PostgreSQL 12.2–17.1 ms), holds all 200,000 fetched rows in **89
MiB** RSS, and stops a running query in **0.9 ms** median (DuckDB 8.7, PostgreSQL 2.4) over about 700 Run/Stop cycles
per kind, RSS growing less than 0.5 MiB. Idle with a connected console it uses no CPU in the terminal and 2–3 ticks per
10 s in the GUI (246 MiB). Lenz Code and Lenz Diff measured against `main` show no difference beyond the run-to-run
spread, except Diff's GUI RSS 1.4 MiB higher after launch, all of it the executable's own resident pages. Stripped
`lenz-sql` is 10% and `lenz-sql-tui` 15% larger than Lenz Code's. See the [release validation
measurements](optimization-notebook.md#lenz-sql-release-validation--2026-12-07); Redshift, macOS and Windows are
unmeasured.

A dashboard of 20 charts with 10,000 rows each follows the pointer in **4.4–4.8 ms** a frame in the window and **2.0–2.1 ms** in the
terminal, and scrolls in 4.7–4.9 and 3.3–3.6 ms (medians, without the graphics card's part). It adds about 52 MiB while
it is open. One chart of 50,000 points repaints in 0.9 ms, a line of as many in 11 ms. See the [chart and dashboard
measurements](optimization-notebook.md#lenz-sql-charts-and-dashboards--2026-12-29).

A pivot table of 200,000 rows is computed in **58–92 ms** for a small one and about 270 ms at the largest. Two results of 200,000 rows
are compared in **219–276 ms**, beside the frame. See the [pivot](optimization-notebook.md#lenz-sql-pivot-tables--2026-12-29) and
[comparison](optimization-notebook.md#lenz-sql-comparing-two-results--2026-12-29) measurements.

**Query plans.** A plan of 2,000 steps opens in about **120 ms** in both apps and adds about 1 ms to a frame of the window. See the
[measurements](optimization-notebook.md#lenz-sql-query-plans--2026-12-29).

**Schema diagram.** 300 tables open in about **24 ms** from SQLite and follow the pointer in **0.9–1.9 ms** a frame in the window. See the
[measurements](optimization-notebook.md#lenz-sql-schema-diagram--2026-12-30).

### Lenz Code

A bounded SQL completion check (512 tables × 16 columns, Linux release, ten alternating pairs)
measured **1.84→1.86 ms per completion** after the default-schema fix; paired differences varied in both
directions. This is core computation, not popup latency; see the [SQL completion notes](optimization-notebook.md#sql-metadata-completion--2026-10-29).

A Linux release project-edit check completed **4,220 cycles in 120 seconds**, each replacing
4,000 matches across 40 files and checking exact per-file Undo and disk bytes. Core preview/Apply
medians were **2.33/10.45 ms**; see [validation results and frontend measurement limits](research/project-replace-rename-validation.md).

The internal snapshot migration measured core text availability at **0.888 → 0.912–0.976 ms**
for the 945,000-byte fixture; the measured performance exception was accepted. This endpoint
excludes frontend painting and does not enable editing. See the [snapshot measurements](research/code-snapshot-migration-performance.md)
for repeated timing, sustained memory, unsuccessful experiments and remaining limits.

The combined rendering/analysis migration added **0.72 ms / 9.87 ms** to syntax
readiness for 56 KB / roughly 1 MiB fixtures and **1.79 MiB** settled stress RSS;
these documented costs were accepted. Cached navigation improved. See the
[completed snapshot batch](research/code-snapshot-batch-08-10.md) for the
phased validation, measurements and remaining limits.

Pending syntax and semantic colours stay on unchanged text while checks run. A Java component probe after 512
edits measured **0.471 ms** for 60 rows of combined mapped colour lookup; this excludes painting and display latency.
Long completion documentation is shaped in cancellable background work. See the
[editor polish findings](optimization-notebook.md#editor-polish--2026-10-28) and
[data editor checks](optimization-notebook.md#data-editor-and-syntax-checks--2026-10-28) for scope and evidence limits.
Inline diagnostics paint outside source text; matched short native error-present editing measured **5.04→5.05 s**
of process CPU over about 3.46 s of input. See the [inline diagnostic measurements](optimization-notebook.md#inline-diagnostics-and-explorer-error-styling--2026-10-28)
for memory, feedback endpoints and unverified platforms.

Explorer copy/history checks include actual Wayland/Nautilus file paste and a checksum-verified 32 MiB folder copy.
Matched GUI typing CPU remained **5.21→5.21 s**; repeated terminal arrow-key feedback was **0.659→0.651 ms** to first
PTY bytes. See the [explorer measurements](optimization-notebook.md#explorer-commands-and-file-clipboard--2026-10-29)
for memory, workload scope and unverified platforms.

The AI features, built in by default and off until turned on in the application menu, add **1.3 MB** to the desktop program and
**1.2 MB** to the terminal one. In alternating Linux release runs against a build without them, start, memory with ten tabs,
editing and idle wake-ups stay within the spread between runs, with the setting off or on. With a Walkthrough of twelve steps open
a desktop frame takes **0.40 ms** against 0.20 ms, a terminal frame **0.24 ms** against 0.20 ms, and a key typed in 10,000 lines about
**0.4 ms** more. A canvas adds **0.03 ms** to a desktop frame and a map of 40 stops **0.3 ms**. An agent's own memory is its own, as in any
terminal. See the
[notebook](optimization-notebook.md#what-the-ai-features-cost--2026-12-20).

Running and debugging takes nothing until you first choose Run or Debug. Each language was measured against the build before
it: opening a project, typing, saving and memory with ten tabs stay within the spread between runs, except 5–10 MiB more in a
40,000-file Go folder with test files open. The newest languages (C, C++, Kotlin, Blood, Rattle and shell scripts) add
**3.2 MB** to the desktop program and **4.1 MB** to the terminal one. See the
[notebook](optimization-notebook.md#running-and-debugging-in-eleven-languages--2026-12-27).

Language Tools takes nothing until you open it: launch, input and memory with ten tabs stay within the spread between runs, and
opening and closing the page 20 times adds 0.6 MiB in the desktop editor and 0.2 in the terminal one. It adds **0.4 MB** to the
desktop program and **0.3 MB** to the terminal one. See the [notebook](optimization-notebook.md#language-tools--2026-12-29).

Running Ruby tests leaves ordinary files unchanged. A test file's background parse takes **2–10%** longer, after its text
is shown: **25.5→27.9 ms** at 56 KB and **495.7→520.3 ms** at 1 MiB. Drawing it with a run control on every test costs
about **34 µs** more per desktop frame (**274→308 µs**). These figures come from alternating Linux release pairs. Both
costs are **pending agreement**; see the
[notebook entry](optimization-notebook.md#running-ruby-tests-parse-walk-and-run-controls--2026-12-02).

Against 0.0.6 in alternating Linux release pairs, 0.0.7 opens a 2,000-line file in
**~164 ms p95 versus ~145 ms**, holds **~186 versus ~181 MiB** for ten tabs, and the TUI
holds **~50 versus ~36 MiB** on 100,000 lines with faster input feedback (0.63 versus 0.77 ms).
Project search over 9,000 matches completes in **~17 versus 6.5 ms** (TUI). The
[0.0.7 performance report](code/release-0.0.7-performance.md) has both pairs and attribution.

Linux release build on a private Xvfb display with Mesa software rendering;
generated Rust files, language servers disabled. Startup measures the first content-frame
marker, before GPU presentation and without waiting for syntax highlighting.

| Measurement | Result |
|---|---:|
| Open a 2,000-line Rust file, warm Lenz Code cache (20 launches) | 153 ms median · 156 ms p95 |
| Same file, fresh Lenz Code cache (20 launches) | 152 ms median · 156 ms p95 |
| Ten kept tabs, 20,000 source lines total | 164 MiB settled RSS · 164 MiB peak RSS |

The warm OS page cache and shader cache were retained in both startup cases;
"fresh" means an empty Lenz Code cache. Memory covers Lenz Code process, not language
servers or GPU allocations. See [Lenz Code measurements](code/performance.md) for
raw samples, fixture details, reproduction and limits.

The bounded-source GUI migration measured **142.45→142.39 ms** startup in eight
alternating release pairs, **172.50→172.03 MiB** settled RSS for ten kept tabs, and
matching 15-second wrapped/unwrapped repaint intervals. These use a separate generated
fixture and owned software display; see the [migration measurements](research/code-snapshot-gui.md)
for endpoints and limits, and the [completed batch checks](research/code-snapshot-batch-08-10.md).

The 11–18 editor batch measured core first-text increases of **35 µs / 405 µs** for 50 KB / 945 KB,
TUI first content **7.90→12.07 ms**, and about **20% fewer mixed-stress iterations**. TUI post-workflow
RSS reached **46.42 MiB versus 37.73 MiB**, with a lower candidate band also observed. These new costs
were explicitly accepted on 2026-10-24. GUI startup/cadence remain similar in these software-display samples;
actual scrolling is now checked with changing source crops. See the
[batch performance report](research/code-editor-batch-11-18-performance.md) for all distributions,
RSS/ownership limits, the retained baseline failure and new Save/history measurements.

The 14–23 foundation candidate passes the phased local gate and native Linux input/close checks.
Its paired runs preserve startup/navigation and core-stress throughput, while sustained editing completes
**5.8% fewer cycles**, with **0.048–0.319 ms** higher matched-history edit medians and **0.676 MiB**
more TUI startup RSS. These costs were explicitly accepted on 2026-10-24 and activation merged; see the
[foundation batch report](research/code-editor-foundation-batch-14-23.md) for memory phases,
retained-history proof, source identities and unverified targets.

The integrated terminal editor opened 100,000 plain-text lines in 6.76 ms median
(seven launches), with 0.50 ms median page feedback and 35.9 MiB RSS after a
60-second navigation run. Timings end at PTY bytes, and RSS excludes GPU and
language-server memory. See [Lenz Code TUI verification](code/tui-performance.md)
for the standalone comparison, raw evidence and unverified workloads.

With the terminal panel unopened, matched Linux releases measured warm GUI window mapping
**96.87→96.05 ms** (1,000-line file) and TUI first content **5.79→5.54 ms** (10,000 lines).
Settled RSS medians were **248.75→250.80 MiB** for 100,000-line GUI editing and
**19.77→20.02 MiB** for the 10,000-line TUI, with overlapping run ranges. These short samples
do not establish a speedup or exclude smaller costs. Separate terminal-output checks passed
15 seconds in each adapter and 60 seconds in the core; see the
[terminal validation notes](optimization-notebook.md#integrated-terminal-tabs--2026-10-29)
for workload boundaries, retained attempts and unverified platforms.

Follow-up release checks cover terminal tab names, Find, selected empty lines and search caret input.
Warm GUI mapping was **97.00→96.13 ms** and TUI first content **5.32→5.61 ms**; these are
observations, not speedup claims. Precise GUI edit-latency preservation remains unverified after
controlled repeats; see the [interaction validation](optimization-notebook.md#terminal-interaction-refinements--2026-10-29).

Lazy library browsing revealed a 1,000-file library in 0.811 ms in the shared core, leaving an unopened
10,000-file subtree unread. Paired GUI RSS was 168.78→168.88 MiB; this is a Linux software-rendered sample,
not a native macOS guarantee. See [library browsing validation](code/performance.md#dependency-libraries-in-the-explorer--2026-10-21)
for startup, interaction, cancellation, memory and test limits.

Journey-input checks retained 20-second long-search runs: GUI feedback was 22.82→23.36 ms and terminal
feedback 0.268→0.319 ms. Code TUI retained about 0.6–0.8 MiB more file-backed RSS, with anonymous RSS
unchanged; GUI memory ranges overlapped on repeat. These are feedback and residency measurements,
not completed-frame times or leak proof. See the [journey validation notes](optimization-notebook.md#journey-input-and-comparison-entry-2026-11-08).

The Markdown reading views embed their fonts (2.1 MB in each GUI app) and register a family only when a preview first
needs it: launch time (127.9 → 127.8 ms) and ten-tab memory (179.9 → 180.1 MiB) are unchanged. The first preview a
process opens takes 22–31 ms longer from the key press (85–87 → 109–118 ms on this 62 KB README); later layouts are as
fast as before (about 43 ms), and memory with a preview open is about 3.5 MiB lower. See the
[reading-view measurements](optimization-notebook.md#reading-views-embedded-fonts-and-the-page-layout--2026-11-29).

### Diff and merge

Linux desktop, release builds, medians of three warm launches; the GUI on a software-rendered private X display, the TUI in a 120×36 pseudo-terminal:

| Operation | GUI | TUI |
|---|---:|---:|
| Open a small text comparison | 105 ms · 186 MiB | 8 ms · 10 MiB |
| Open a generated 100k-line comparison | 161 ms · 240 MiB | 28 ms · 55 MiB |
| Open two 4096×4096 PNGs | 187 ms · 706 MiB | 51 ms · 139 MiB |
| Open a 100k-line three-way merge | 249 ms · 307 MiB | 153 ms · 115 MiB |
| Open the repository log (500 commits) | 115 ms · 187 MiB | 7 ms · 10 MiB |
| Page Down in a 100k-line diff | 15.6 ms | 0.6 ms |
| Move through the repository log | 8.6 ms | 0.3 ms |

Opening times run to the GUI's first paint and the TUI's first comparison text; memory is RSS three seconds later (on macOS, the physical footprint). Interaction times are first feedback after the key, not a completed frame on a physical display. Syntax highlighting finishes after first content (0.5–0.9 s on 100k-line inputs in the TUI); a file whose parse and highlighting would take longer than 10 s is shown as plain text instead, with a note in the status line (in Lenz Code, under Problems). On an Apple M2 Mac, GUI first paint is 231–401 ms; see the [macOS results](#macos).

Folder comparison now streams file contents for equality and rename detection, retaining at most 1 MiB of tiny-file bodies. In a paired Linux release probe with 128 MiB of renamed files, core listing time fell from 232 to 75 ms and peak process RSS from 138.5 to 7.0 MiB. A 31-pair small-folder repeat found overlapping timings. These numbers exclude frontend painting and archive expansion; see the [folder comparison measurements](optimization-notebook.md#review-fixes-after-0013--2026-11-09).

Opening a changed archive as a folder compares its files by content. 0.0.18 made that content a SHA-256 of each member's extracted bytes, rather than the archive's stored CRC-32: a 5,000 × 2 KiB zip pair went from **3.4 to 46.9 ms** and a 32 × 2 MiB pair from **2.9 to 113.2 ms**, with tars 1.4–2.8× slower. Two zips, each at most 64 MiB, now skip members whose stored bytes match: **45.2 → 4.5 ms** and **111.8 → 7.2 ms** in six alternating pairs. A larger pair is listed one archive at a time as before, so it holds half the memory: two 200 MiB zips took 236 ms and 199 MiB of peak growth, against 71 ms and 399 MiB if paired. Small-member tars went 37.8 → 34.2 ms (gzip) and 29.7 → 25.6 ms (Zstd). A zip pair repacked at another level, where every member is still decompressed, stays at 43 and 135 ms. Other 0.0.18 hardening costs: Lenz Code's PostgreSQL syntax check about **1 → 30 µs** (a 256 MiB-stack parser thread), folder listing inside Git **+2.3 ms** per repository level, and loading an SVG comparison **+2.4 ms** to keep its source. These are core timings without frontends; see the [archive and hardening measurements](optimization-notebook.md#0018-hardening-costs-and-zip-member-comparison--2026-11-20).

In a shared-core release fixture with 5,001 branches and 25 worktrees, incremental loading reduced first-comparison readiness from 114 to 10 ms and first-branch readiness from 105 to 35 ms (six samples). The sidebar initially retains 20 branches and offers **Load more**; worktree details finish in the background. These timings exclude frontend painting and GitHub access; see the [repository loading measurements](optimization-notebook.md#2026-10-17-incremental-repository-loading-and-pr-reading).

The maintainer accepted about 7.5 MiB more settled GUI RSS and 0.05–0.07 seconds more startup CPU on the Linux software-rendered fixtures after checking the changes on Linux. Most extra repository RSS is one additional window-sized graphics allocation; hardware-rendered memory use remains unverified.

Lenz Code/Diff sharing checks on this Linux experiment measured 35.8→35.1 ms to observe Lenz Code window, 36.3→37.3 ms for Diff, and 6.0→6.4 ms to TUI content (16 alternating pairs). These GUI endpoints precede first paint and cannot replace the table above. Timing repeats found no consistent regression; see the [shared-feature verification](shared-features-performance.md) for memory, stress and limits.

The bottom commit-panel checks measured GUI alternating scroll feedback at 11.89→11.93 ms and TUI feedback at 0.486→0.451 ms. Hardware-rendered log first paint measured 137→134 ms; 15-minute GUI/TUI runs passed with comparable memory growth and matching GPU allocation plateaus. See the [panel verification](commit-panel-performance.md) for startup, Find, memory, stress, and measurement limits.

The dependency refresh measured Lenz Code GUI startup at 163.57→163.75 ms to the
first received client image and TUI content at 7.695→7.981 ms in alternating
release runs. Both full suites passed 75 cases. These startup endpoints differ
from the historical content-frame figures above; see the
[refresh measurements](#dependency-refresh-2026-10-18) for
memory, repeated outliers and the slower image microbenchmark.

Lenz Code editor-polish checks measured ordinary GUI editing at 191.67→191.85 MiB settled RSS
and TUI input feedback at 0.726→0.699 ms in three alternating release pairs. The full local gate
and private-display editing checks pass; see the [editor-polish experiments and limits](optimization-notebook.md#editor-polish-and-bounded-markdown-work--2026-10-29).

Lenz Code theme-chooser parity measured GUI first client image at 157.02→154.04 ms,
menu feedback at 25.11→23.39 ms and RSS at 173.61→173.44 MiB in seven alternating
release pairs. See the [theme checks](code/performance.md#theme-chooser-parity-2026-10-18)
for terminal measurements, actual input and short stress limits.

Lenz Code toolbar/status checks repeated the GUI comparison at 157.35→159.47 ms
first client image and 24.13→24.40 ms menu feedback; TUI source receipt was
8.88→8.80 ms. Pair variation includes zero timing difference. Initial GUI RSS
rose slightly while sustained RSS settled below baseline in both rounds; see the
[chrome measurements](code/performance.md#reader-chrome-parity-2026-10-18)
for the complete results and 60-second status/copy/resize checks.

Lenz Code trackpad/progress checks measured first content at 126.78→126.65 ms in
four alternating release pairs, with comparable scrolling and memory during a
2,001-file Ruby project load. See the [scrolling checks](code/performance.md#trackpad-scrolling-and-indexing-progress-2026-10-21)
for server setup, repeated measurements and unverified native macOS behavior.

Diff and Lenz Code now share GUI wheel conversion and fractional-step handling. Final
release pairs measured wheel feedback at 27.04→27.23 ms for Diff and 25.53→26.11 ms
for Lenz Code; see the [shared scrolling checks](code/performance.md#shared-gui-wheel-input-2026-10-21)
for startup, repeated timing variation, memory, short stress and native-platform limits.

On a pinned large Discourse Rails checkout, optional project/tooling-gem exclusions reduced Ruby LSP 0.26.11
readiness from 13.20 to 10.67 seconds (19.2%) and peak combined core/server RSS from 748 to 648 MiB.
Project-file exclusions remain opt-in; tooling-gem exclusions now default on and can be disabled. See the [Rails indexing experiment](code/performance.md#large-rails-indexing-experiment-2026-10-21)
for configuration, rejected approaches and the Linux-only measurement limits.
An [editor-practices follow-up](code/performance.md#editor-lsp-practices-trial-2026-10-21) kept default
project-file coverage and excluded tooling gems only: readiness measured 13.33→11.94 seconds (10.4%), with one server
reused across 1,062 file switches in a 30-second shared-core check.
The implemented [project settings check](code/performance.md#project-scoped-lsp-settings-2026-10-21)
measured default readiness at 13.86→13.78 seconds and the new binary's scoped tooling profile at 12.92 seconds
(6.2% below its defaults). The full local gate passed; native macOS remains unverified.

An isolated [persistent-index experiment](code/performance.md#persistent-index-prototypes-2026-10-21)
made the complete local declaration index available in 7.89→0.49 seconds on reopening Discourse,
with Ruby LSP readiness at 14.45→13.55 seconds and sampled CPU time at 22.67→13.95 CPU-seconds.
Those were prototype measurements: combined startup peak RSS was 26.7 MiB higher;
metadata-only validation and simple Ruby gem-record replay failed correctness checks.

The shared [checkout recovery fix](code/performance.md#checkout-and-watcher-recovery-2026-10-21)
now refreshes local declarations and Ruby LSP after directory changes or lost watcher events.
In a live Discourse A → B → A test, affected-directory declarations recovered in about 0.11 seconds;
simulated event loss required a full background rebuild of about 7.6 seconds. Default Ruby LSP startup
measured 12.83→12.61 seconds; this fixes stale results without introducing the experimental cache.

Saved declaration reuse and Ruby tooling-gem exclusions now have **On/Off** controls in F2 and the shared
command menu, alongside **Rebuild Project Index**. Both optimizations default on; explicit Ruby settings
take precedence. In the [implemented settings comparison](code/performance.md#configurable-index-reuse-and-rebuild-2026-10-21),
reopening Discourse completed local declarations in **8.12→0.52 seconds**, Ruby LSP reached Ready in
**14.05→11.61 seconds**, and peak combined RSS measured **727→682 MiB**. First-time Ruby startup measured
**12.07 seconds**. Cache-only mode retained higher combined RSS; see the report for that tradeoff, frontend
repeats and unverified native macOS behavior. [Controls and settings](code/providers.md#saved-declarations-and-rebuilding).

The [cross-language check](code/performance.md#cross-language-index-validation-2026-10-21) covers all nine
other declaration grammars. On generated 1,200-file corpora, saved declarations complete in **21–23 ms**,
versus **164–347 ms** with reuse disabled (three samples per case). First-time cache creation adds **5–16 ms**.
Ten real-server scenarios pass definition, changed-content, rebuild and opt-out checks. These are local-index
timings and focused semantic checks; full language-server indexing and native macOS performance remain separate.

Since 0.0.26 the saved index is written every five seconds while a folder is still being indexed, a new release
keeps it unless the declaration extractor or a dependency changed, and two of the three background workers parse
each chunk. In the [saved-index and two-worker comparison](code/performance.md#saved-index-kept-and-two-index-workers-2026-12-05),
a first open of 5,123 Rust files reached a complete index in **7.87→4.44 seconds** (medians of five), and an open
after closing six seconds into indexing in **7.5→2.7 seconds**. Peak RSS after the first open of a 548-file folder
with very large files rose **58–59→75–78 MiB**, an accepted tradeoff. The apps' frames while indexing, a slow disk
and native macOS remain unmeasured.

Further [isolated experiments](code/performance.md#further-indexing-experiments-2026-10-21) reduce
content-validated overflow recovery **5.50→0.81 seconds**, but extra directory scanning regresses routine
updates. A lighter saved-index path improves isolated local indexing **250→237 ms**. A retained Ruby-server
helper reduces checked reconnect **12.33→0.96 seconds**, at about **699 MiB** idle residency. These prototypes
are recorded separately from the implementation below; the lighter cache path and retained-server helper
remain deferred.

The implemented [overflow recovery](code/performance.md#content-aware-overflow-recovery-2026-10-21)
reuses existing background index reads to skip Ruby LSP notifications for unchanged contents. On Discourse,
three paired runs improve recovery through exact semantic checks **5.56→1.14 seconds** (about **4.9×**),
with ordinary directory updates **0.58→0.50 seconds**. The existing saved-index toggle disables this filtering,
and explicit rebuild remains available in both frontends. Cold server indexing remains around **11–12 seconds**;
the report includes repeat measurements, the small retained-digest memory cost and unverified native macOS behavior.

The [editor Find update](research/editor-feedback-setup-search-validation.md) measures completed hot
scans over 100,000 ASCII lines at **7.17→1.97 ms** for an absent literal and **16.19→1.48 ms** for a sparse
case-sensitive literal. Dense, Unicode and regex cases remain comparable in three normal-release process
pairs. These are matcher/collection timings, excluding document loading and frontend presentation.
Three standalone TUI release pairs measure completed Find and reveal at **9.88→3.45 ms** on the
100,000-line fixture, with exact selection, resize, terminal-restoration and sustained-work checks.

## Reproduce

```sh
# Full suite: components, terminal PTY probes, GUI startup and interactions on a private Xvfb.
python3 scripts/perf-suite.py --profile full --output perf-results/full

# TUI startup and key feedback over the same fixtures.
python3 scripts/tui-startup-bench.py --app target/release/lenz-tui \
  --fixtures perf-results/full/fixtures > perf-results/full/tui-startup.jsonl

# On macOS, add native windows to the GUI startup matrix.
python3 scripts/perf-suite.py --profile full --ui native --output perf-results/mac-full
```

See the [benchmark guide](benchmarking.md) for comparison against a baseline, regression gates and measurement boundaries, and the [release checklist](release-checklist.md) for the physical-display walkthrough.
