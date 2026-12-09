# Lenz 0.0.32 beta validation — 2026-12-09

Release source: `be5aa65`, annotated tag `v0.0.32`, after PR #97 (Lenz SQL: visual polish, table
editing, grid menu, diagram and database tools in both adapters) and `48b20be` (an SSH host or user
is never read as an `ssh` option).
[Lenz 0.0.32 beta](https://github.com/aantoniadis/lenz/releases/tag/v0.0.32)
was published at 14:34:11 UTC on 2026-12-09.

## Local gates

`scripts/ci-local.sh` ran on the PR head with the SSH fix before the squash merge and, through the
pre-push hook, on the release commit, with the repository Cargo profiles and no compiler or profile
overrides. Both runs passed. The PR's PostgreSQL checks ran against a local PostgreSQL 16 during
development and were not repeated for the release. The Windows lint (`LENZ_CHECK_WINDOWS=1`) was
not run; the native Windows runner covers that build.

## Performance

`scripts/perf-check.sh` passed every budget on the release source (exit 0). It was not compared
alternately with 0.0.31. The new Lenz SQL features were not timed.

## Native packages and publication

Native builds: the tag push's `release.yml` run
([48318581653](https://github.com/aantoniadis/lenz/actions/runs/48318581653)); all four package
jobs and their package checks passed. Verification/publisher:
[48318628671](https://github.com/aantoniadis/lenz/actions/runs/48318628671), the 0.0.30 preparer
and publisher with the version and source commit changed. It verified all eight downloads against
release digests, checksum sidecars and build artifacts, and ran the packaged Linux launch and
editing checks before publishing the beta. An earlier run of the publish branch
([48318591351](https://github.com/aantoniadis/lenz/actions/runs/48318591351)) lacked its scripts
and failed before publishing anything.

| Archive target | SHA-256 |
| --- | --- |
| Apple Silicon | `39b4c0ff12080129fcea8d419be98603c92a6f0d032b294e27c04f7d73f18fba` |
| Linux ARM64 | `dcab1744e10dc0a57428a0c850890f45b5e8e644c678e0154ac44943da0864b3` |
| Linux x86_64 | `b4ca57285534a3c8c07a451940e09e2a402ef5a353af4946bbfbfa49e65b3d36` |
| Windows x64 | `d971cd6ac954f973d746b13b14635625f825caa6c6f2bf950d69c892c8c26982` |

Homebrew and repository Arch metadata use the published sidecars. A fresh Homebrew
installation on every supported platform is not claimed.

## Limits

No interactive walkthrough of the packaged release was recorded. Table editing, the diagram and
the database tools are unverified on native macOS and a Windows desktop; DuckDB's Object Details
and editing, and SSH tunnels to a live bastion, have not been tried. Native AppKit/macOS
interaction, physical-display timing, trackpads, fresh Homebrew installs on each platform and live
Redshift remain unverified. macOS packages are ad-hoc signed and Windows executables are not
code-signed. An AUR submission is not claimed.
