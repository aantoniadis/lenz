# Lenz 0.0.31 beta validation — 2026-12-09

Release source: `e5de7e7`, annotated tag `v0.0.31`, after PR #96 (Lenz SQL: resizable panes,
embedded icons, panel filter, SQL fixes).
[Lenz 0.0.31 beta](https://github.com/aantoniadis/lenz/releases/tag/v0.0.31)
was published at 08:50:03 UTC on 2026-12-09.

## Local gates

`scripts/ci-local.sh` ran on the PR head before its squash merge and, through the pre-push hook,
on the release commit, with the repository Cargo profiles and no compiler or profile overrides.
Both runs passed. The PR's PostgreSQL `numeric` and `timestamptz` checks ran against a disposable
local server during development and were not repeated for the release. The Windows lint
(`LENZ_CHECK_WINDOWS=1`) was not run; the native Windows runner covers that build.

## Performance

`scripts/perf-check.sh` passed every budget on the release source (exit 0). It was not compared
alternately with 0.0.30.

Lenz SQL's panel filter over 50,000 columns took 0.6–16 ms per keystroke, and a bar chart over
200,000 text categories plotted in 75 ms (the first 1,000 drawn). Lenz Code changes only in the
font its find widget draws with; it was not compared alternately with 0.0.30. The pane, side bar
and icon changes were not otherwise timed.

## Native packages and publication

Native builds: the tag push's `release.yml` run
([48257947416](https://github.com/aantoniadis/lenz/actions/runs/48257947416)); all four package
jobs and their package checks passed. Verification/publisher:
[48257952261](https://github.com/aantoniadis/lenz/actions/runs/48257952261), the 0.0.30 preparer
and publisher with the version and source commit changed. It verified all eight downloads against
release digests, checksum sidecars and build artifacts, and ran the packaged Linux launch and
editing checks before publishing the beta.

| Archive target | SHA-256 |
| --- | --- |
| Apple Silicon | `4137028069f4069740852a5ace2a816fb9ecd55ee766d17d043cc6e9e4252da9` |
| Linux ARM64 | `e20671540585ea2dc73e37ed7b97d961d53a49a6080c7e9c58b436327030e71a` |
| Linux x86_64 | `2fb2a099715b10c9aa29d90edd4c1a200583f3702eb50ca97256782f3ce9a0f6` |
| Windows x64 | `a4e5483bd44f965f46598bc789ba207178a2dff89276309d046db59c650a46af` |

Homebrew and repository Arch metadata use the published sidecars. A fresh Homebrew
installation on every supported platform is not claimed.

## Limits

No interactive walkthrough of the packaged release was recorded. The embedded icon font was
checked on the Linux text system only; the resizable panes, panel filter and icons are unverified
on native macOS and a Windows desktop. Native AppKit/macOS interaction, physical-display timing,
trackpads, fresh Homebrew installs on each platform and live Redshift remain unverified. macOS
packages are ad-hoc signed and Windows executables are not code-signed. An AUR submission is not
claimed.
