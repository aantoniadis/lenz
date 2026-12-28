# Lenz 0.0.37 beta validation — 2026-12-28

Release source: `e7d353a`, annotated tag `v0.0.37`, after PR #106 (Lenz Code: run, test and debug programs in eleven
languages). [Lenz 0.0.37 beta](https://github.com/aantoniadis/lenz/releases/tag/v0.0.37) was published at 11:33:12 UTC on
2026-12-28.

## Local gates

`scripts/ci-local.sh full` passed on the release commit, with the repository Cargo profiles and no compiler or profile
overrides: 6,554 tests, none failed. The stripped `lenz` is 88,581,448 bytes, under the 90,000,000-byte limit.

The tests that use each language's real tools are opt-in and not part of the gate. They passed on the pull request's code
for every language except Rattle, whose compiler and Bazel were not used.

## Performance

`scripts/perf-check.sh` passed every budget on the release source (exit 0). Each step of the work was measured against the
step before it ([notebook](../optimization-notebook.md#running-and-debugging-in-eleven-languages--2026-12-27)); the release
as a whole was not compared with 0.0.36.

## Native packages and publication

A test build of the merged pull request
([52257511597](https://github.com/aantoniadis/lenz/actions/runs/52257511597)) passed on all four platforms before the tag.
The tag push's build ([52270221407](https://github.com/aantoniadis/lenz/actions/runs/52270221407)) then passed the four
package checks and the release job. In both runs the macOS job got no runner at first and passed on the second attempt.

Verification/publisher: the 0.0.36 preparer and publisher with the version and source commit changed
([52286112707](https://github.com/aantoniadis/lenz/actions/runs/52286112707)). It verified all eight downloads against
the build's artifacts, checked the packaged Linux command lines, desktop and terminal launches, and published the beta.

| Archive target | SHA-256 |
| --- | --- |
| Apple Silicon | `984a9f6722534976343d5a6e0772bb656fa47f20761d5aef6bc44c0062f2353d` |
| Linux ARM64 | `2d9dac39adae24c6ef4e282ed8d95b77d0c72c8715ab40450cc2c4f48095f080` |
| Linux x86_64 | `800b3668e08397c55b3ee223c4e6b056213d2675b92a37eafc6923efab990364` |
| Windows x64 | `cf9038bec3a6761e79f7d5b9d6eaeb792127ee676bb6e8bedec776a5bd6a9316` |

Homebrew and repository Arch metadata use the published sidecars. A fresh Homebrew installation on every supported
platform is not claimed.

## Limits

Running, testing and debugging programs was tried on Linux only; on macOS and Windows it was built and not run. No
interactive walkthrough of the packaged release was recorded. Physical-display timing, trackpads, a Windows desktop, fresh
Homebrew installs on each platform and live Redshift remain unverified. macOS packages are ad-hoc signed and Windows
executables are not code-signed. An AUR submission is not claimed.
