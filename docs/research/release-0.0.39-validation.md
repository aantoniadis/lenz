# Lenz 0.0.39 beta validation — 2026-12-30

Release source: `abaa4b0`, annotated tag `v0.0.39`, after PR #117 (Lenz SQL: the schema diagram rebuilt, and fixes to
dashboards, Search Everywhere and the window's close button).
[Lenz 0.0.39 beta](https://github.com/aantoniadis/lenz/releases/tag/v0.0.39) was published at 14:38:41 UTC on 2026-12-30.

## Local gates

`scripts/ci-local.sh --release` passed on the release commit: 5,943 tests, none failed, 211 opt-in tests not run. The
stripped `lenz` is 88,584,264 bytes, under the 90,000,000-byte limit.

## Performance

`scripts/perf-check.sh` passed on the release commit, every budget within its limit. Lenz SQL's startup, memory and diagram
timings are in the [notebook](../optimization-notebook.md#lenz-sql-schema-diagram--2026-12-30).

## Native packages and publication

The tag push's build ([52756692494](https://github.com/aantoniadis/lenz/actions/runs/52756692494)) passed on Linux x86_64,
Linux ARM64 and Windows on the first attempt. GitHub had no macOS runner free and cancelled that job before it started;
its second attempt, on the same commit, passed, and so did the release job.

Verification/publisher: the 0.0.38 preparer and publisher with the version and source commit changed
([52771673884](https://github.com/aantoniadis/lenz/actions/runs/52771673884)). It verified all eight downloads against
the build's artifacts, checked the packaged Linux command lines, desktop and terminal launches, and published the beta.
The same five package checks had passed locally on the build's Linux x86_64 archive, where the schema diagram was opened
and searched too.

| Archive target | SHA-256 |
| --- | --- |
| Apple Silicon | `f7d57b3b6d3a0e4d073b50fe05d5a59f29ad543f0e64164fde4155aff3f52a62` |
| Linux ARM64 | `7d3d4d352a22ad694d3d85b50208125026ef161eb54e1ba1043e56d0d5a4e822` |
| Linux x86_64 | `3f899434a89593dc7c8ec0b43a85ad2a44849b1443dcff64be15637eccd60bcd` |
| Windows x64 | `0246045b284848996ff89ba9ecbd844d0a0e4b7652fa81cd34422cafd95ae714` |

Homebrew and repository Arch metadata use the published sidecars. A fresh Homebrew installation on every supported
platform is not claimed.

## Limits

Native macOS, where the close button's fault was reported, a Windows desktop, physical-display timing, trackpads, fresh
Homebrew installs, and the schema diagram on PostgreSQL, Redshift and DuckDB remain unverified. macOS packages are ad-hoc
signed and Windows executables are not code-signed. An AUR submission is not claimed.
