# Lenz 0.0.38 beta validation — 2026-12-30

Release source: `1b5ecd6`, annotated tag `v0.0.38`, after PRs #107 to #116 (Lenz SQL: charts, dashboards, comparing
results and query plans; Lenz Code: test results as a tree and Language Tools).
[Lenz 0.0.38 beta](https://github.com/aantoniadis/lenz/releases/tag/v0.0.38) was published at 09:39:29 UTC on 2026-12-30.

## Local gates

`scripts/ci-local.sh --release` passed on the release commit: 5,924 tests, none failed, 209 opt-in tests not run. The
stripped `lenz` is 88,583,624 bytes, under the 90,000,000-byte limit.

The first push of the tag, on the commit before, was stopped by the gate, and nothing had been published. Four tests had
found that Lenz SQL could not read measured plans from DuckDB 2.0.0; three others did not wait for what they need on a busy
computer. PR #116 mends them and the tag was made again. The plan tests pass with DuckDB 2.0.0 and 2.0.1.

## Performance

`scripts/perf-check.sh` was not run on the release commit. It was run before PR #116, whose only change to the
applications is how an operator's name is read from a DuckDB plan. One budget, the time to lay out a large comparison, is
at its limit on that machine and went over it in some runs; 0.0.37 takes the same time there. Lenz SQL's startup with
query plans is in the [notebook](../optimization-notebook.md#lenz-sql-query-plans--2026-12-29).

## Native packages and publication

The tag push's build ([52713661833](https://github.com/aantoniadis/lenz/actions/runs/52713661833)) passed the four package
checks and the release job on the first attempt.

Verification/publisher: the 0.0.37 preparer and publisher with the version and source commit changed
([52722944256](https://github.com/aantoniadis/lenz/actions/runs/52722944256)). It verified all eight downloads against
the build's artifacts, checked the packaged Linux command lines, desktop and terminal launches, and published the beta.
The same five package checks had passed locally on the draft.

| Archive target | SHA-256 |
| --- | --- |
| Apple Silicon | `d3bd3ecd9e1dd58b71295daa2ed227f23e1bdcd4a7e14d8ea08e49b98132e49f` |
| Linux ARM64 | `5589eabd08c570654599a22fc49c01be0e6a765c72e3231d90ed566b8aec9416` |
| Linux x86_64 | `956f94d4ed919684bf068ccb1d6ddbdcfd6c1c525d6f0d5a853dd12755de9b9f` |
| Windows x64 | `e905bc21ba654a9493a97389163bfac274e6fca7e2e419726c312ae22bcffd19` |

Homebrew and repository Arch metadata use the published sidecars. A fresh Homebrew installation on every supported
platform is not claimed.

## Limits

No interactive walkthrough of the packaged release was recorded. Native macOS, a Windows desktop, physical-display timing,
trackpads, fresh Homebrew installs, live Redshift, and the real Claude Code and pi in Lenz SQL remain unverified. macOS
packages are ad-hoc signed and Windows executables are not code-signed. An AUR submission is not claimed.
