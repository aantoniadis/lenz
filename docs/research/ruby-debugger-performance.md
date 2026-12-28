# Run, Debug and breakpoints: performance against the base release (2026-12-18)

Question: do Run Configurations, the debugger and the breakpoint column change Lenz Code's startup, input latency,
idle behaviour or memory when nothing is being run or debugged?

Answer: not measurably. Every metric's range overlaps the base release's over alternating runs; the executables are
about 0.5 MB larger. Nothing runs, reads or allocates for Run or Debug until the first Run or Debug, except one
background read of the project's (usually absent) breakpoints file when a folder opens.

## Builds

| | Source | Built in |
| --- | --- | --- |
| baseline | `e5de7e7` (release 0.0.31) | its own worktree and `target/` |
| candidate | `faa675f` (this work) | its own worktree and `target/` |

Release profile as `Cargo.toml` has it, `lenz-code-tui` built alone (no GUI dependencies) and `lenz-code` with
`perf-probe` for the launch collector. Linux x86_64 container, 4 cores, nothing else running during the measurements.
Raw samples, logs and executable hashes are kept locally in `perf-results/ruby-debugger-{baseline,candidate,compare}/`.

Stripped size: `lenz-code-tui` 69,659,464 → 70,205,896 bytes (+0.8%); `lenz-code` (probe) 98,105,336 → 98,636,536
bytes (+0.5%).

## Terminal (`scripts/code-tui-bench.py`, schema 4)

100,000-line plain text fixture, 30 input rounds, 10 s of stress; 7 runs of each executable, alternating. Every run
passed its 9 correctness checks, exited 0 and restored the terminal.

| Metric | Baseline median [range] | Candidate median [range] |
| --- | --- | --- |
| First feedback | 6.86 ms [5.58–7.92] | 6.61 ms [5.14–13.60] |
| First content | 21.89 ms [20.49–24.96] | 22.58 ms [18.10–25.47] |
| Input, first byte (median of 30) | 0.83 ms [0.75–1.03] | 0.86 ms [0.65–1.12] |
| Stress input, first byte | 1.04 ms [0.96–1.09] | 0.97 ms [0.83–1.09] |
| Idle output / idle CPU | 0 B / 0 s | 0 B / 0 s |
| Settled RSS | 53.13 MiB [49.32–58.13] | 54.16 MiB [50.94–59.54] |
| Peak RSS | 63.27 MiB [55.07–63.88] | 64.11 MiB [56.48–65.04] |

The first three runs alone showed first content 21.96 vs 23.90 ms; four more alternating pairs put both medians
within 0.7 ms with overlapping ranges, so it was not reproducible. The 1 MiB difference in settled RSS medians is
within the run-to-run spread (about 9 MiB) and is not shown to be real by these samples.

## Desktop launch (`scripts/code-launch-bench.py`, schema 2)

Private Xvfb (1600×1000), Mesa lavapipe, the window focused on map; launching on a Ruby file (`posts_controller.rb`,
so the new breakpoint column is drawn), 20 trials per run, 4 runs of each executable, alternating. Medians per run
(ms), then the median of those:

| | Baseline | Candidate |
| --- | --- | --- |
| Warm launch to readable | 171.4, 168.0, 154.7, 166.4 → 167.2 | 174.2, 169.0, 166.2, 166.2 → 167.6 |
| Fresh launch to readable | 168.3, 160.5, 158.0, 168.1 → 164.3 | 159.8, 167.9, 168.4, 160.1 → 164.0 |
| Ten tabs + inventory, settled RSS | 202.5, 202.8, 198.3, 201.3 → 201.9 MiB | 203.2, 205.6, 199.6, 196.9 → 201.4 MiB |

## Again on main 0.0.36, with the whole feature (2026-12-23)

The comparison above was made early, at `faa675f`. The finished feature (hover and inline values, the Run/Debug
Configurations dialog, the debug view's panes and the Evaluate window), rebased onto `cba2352` (0.0.36), was measured
again against that commit. Builds as above, each in its own worktree and `target/`, Rust 1.100.1; raw samples, logs and
executable hashes in `perf-results/pr-check/`.

Stripped size: `lenz-code-tui` 72,533,432 → 73,344,184 bytes (+1.1%); `lenz-code` (probe) 103,490,936 → 104,414,712
bytes (+0.9%).

Terminal, as above, 7 alternating runs each; every run passed its 9 checks:

| Metric | 0.0.36 median [range] | With the debugger median [range] |
| --- | --- | --- |
| First feedback | 7.90 ms [7.31–19.67] | 8.95 ms [6.88–10.16] |
| First content | 27.91 ms [24.08–40.23] | 28.11 ms [23.45–33.31] |
| Input, first byte (median of 30) | 1.41 ms [1.35–1.53] | 1.41 ms [1.35–1.53] |
| Stress input, first byte | 1.81 ms [1.74–1.86] | 1.84 ms [1.78–1.90] |
| Idle output / idle CPU | 0 B / 0 s | 0 B / 0 s |
| Settled RSS | 55.55 MiB [47.96–65.17] | 57.64 MiB [48.84–65.70] |
| Peak RSS | 65.79 MiB [57.87–75.05] | 67.45 MiB [59.27–76.13] |

Paired run by run, the branch was higher in 4 of 7 pairs for first feedback (differences −11.2 to +2.6 ms) and for
settled RSS (−7.5 to +17.7 MiB): the medians' differences are within the spread and not reproducible.

Desktop launch, as above, but the ten tabs from a clean export of the 0.0.36 sources (the ten largest Rust files),
4 alternating runs of 20 trials; medians per run, then their median:

| | 0.0.36 | With the debugger |
| --- | --- | --- |
| Warm launch to readable | 177.6, 201.5, 165.4, 164.5 → 171.5 ms | 192.8, 167.2, 155.4, 155.4 → 161.3 ms |
| Fresh launch to readable | 179.4, 211.8, 165.3, 157.6 → 172.4 ms | 189.0, 168.4, 158.7, 156.3 → 163.6 ms |
| Ten tabs + inventory, settled RSS | 206.4, 213.2, 206.6, 206.9 → 206.8 MiB | 205.7, 205.5, 206.6, 205.7 → 205.7 MiB |
| Ten tabs + inventory, peak RSS | 248.3, 248.6, 248.9, 249.8 → 248.8 MiB | 251.1, 249.5, 249.1, 248.4 → 249.3 MiB |

The launch medians overlap run to run (each side spans over 35 ms); the lower branch median is not a speed-up.

## Not measured

A debug session's own costs (they are the gem's: see [the protocol research](ruby-debugger-dap.md), where requests
answer in under 2 ms except Ruby's own work), long sessions with many stops, large variable trees, GPU memory,
physical display latency, and native macOS.
