# Windows (x64)

**Status: compiles, never run.** The workspace's libraries and the five executables (`lenz`, `lenz-code`,
`lenz-code-tui`, `lenz-diff`, `lenz-diff-tui`) build for Windows x64. No Windows build has run natively, no
release package exists yet, and nothing below has been verified on a Windows machine. Requested in
[issue #76](https://github.com/aantoniadis/lenz/issues/76) (a portable build, no installer).

## How it is checked

From Linux, with the `x86_64-pc-windows-gnu` Rust target and MinGW-w64 (Debian/Ubuntu: `gcc-mingw-w64-x86-64
g++-mingw-w64-x86-64`):

```sh
rustup target add x86_64-pc-windows-gnu
cargo clippy --workspace --locked --target x86_64-pc-windows-gnu -- -D warnings
cargo clippy -p lenz-content --tests --locked --target x86_64-pc-windows-gnu --features git-testing,write-testing,perf-probe -- -D warnings
```

`scripts/ci-local.sh` runs these when the target and MinGW-w64 are installed and skips them otherwise. A release build should
use `x86_64-pc-windows-msvc` on Windows itself; that target has not been built. GPUI is Zed's own Windows
backend at the pinned tag.

The write-path tests in `crates/content/src/write/portable_tests.rs` are the ones meant to run on Windows. They
cross-compile, but could not run under Wine 9.0 (Ubuntu) in the container used: Wine aborts in its own start-up
before loading the test binary. Every other crate's test suite still uses Unix APIs (permission bits, symlinks,
shell-script fixtures) and does not compile for Windows.

## What differs on Windows

| Area | Windows behaviour | Notes |
|---|---|---|
| Saving a file | Written to a temp beside it, then `ReplaceFileW` with a backup name | Keeps the file's ACL, attributes and alternate streams, as keeping owner and group does on Unix. A file with other hard links is written in place, as on Unix. If the final rename fails after the original moved to the backup name, the original is moved back, or kept under that name and reported. |
| File identity | Volume serial number and 64-bit file index | Unique on NTFS. ReFS's 128-bit IDs can collide in 64 bits. |
| Permissions | Only the read-only attribute (shown as mode `0o444` or `0o666`) | New files and private folders take their folder's inherited ACL. A read-only attribute is not restored when Lenz re-creates a file it deleted. |
| Folder `fsync` after a rename | Not done | NTFS journals the rename itself. |
| No-replace rename (explorer, trash restore) | `MoveFileExW` without `MOVEFILE_REPLACE_EXISTING` | |
| Explorer copy change detection | Creation time, size, modification time and attributes | Stable Rust exposes no file index or change time in `Metadata`. |
| Symlinks (Version Picker, discard) | `symlink_file` or `symlink_dir` | Needs Developer Mode or administrator rights. Git's `/` becomes `\`; a target that is not UTF-8 is refused. |
| Archive locations | Container paths must be valid Unicode | Unix accepts any bytes. |
| Launcher | Starts the app as a child sharing the console and passes its exit code on | Unix `exec`s instead, keeping the process ID. Exit codes above 255 report as 1. |
| Choosing a repository in Diff | Starts a fresh process | As on macOS. |
| Syntax arena | `VirtualAlloc` commits the reservation up front | Charged to the commit limit; untouched pages stay unbacked. A refused commit falls back to the C allocator. |
| Terminal restore on SIGTERM/SIGHUP | None | Closing the console window ends the program and the console together. |

## Not available yet

- **Integrated terminal** (Lenz Code): Linux and macOS only, as before. Opening a terminal tab says so.
- **PostgreSQL syntax checking**: `pg_parse` builds libpg_query with `make` and a Unix Makefile, which an MSVC
  build cannot do, so it is left out. The check reports itself unavailable. The formatter's syntax guard parses with
  sqlparser's PostgreSQL dialect instead. Restoring it needs a patched build script or another libpg_query binding.
- **Recoverable deletion**: Lenz's trash is the freedesktop one. Windows (like macOS) offers permanent deletion
  only; the Recycle Bin is not used.
- **Release package**: no `.zip` in the release workflow yet.
- **Console window**: the GUI apps are console-subsystem executables, so a console window opens beside them when
  started from Explorer.

## Unverified

Everything at runtime, in particular `ReplaceFileW` behaviour while other programs hold the file open, `\\?\`
paths from `fs::canonicalize` appearing in the interface or failing comparisons with non-canonical paths, GPUI
rendering and input, crossterm in Windows Terminal and the classic console, language-server installation and
launch, the git lookup, and all performance figures.
