# Windows (x64)

**Status: builds, packages and passes its automated checks on Windows; no app has been opened there.** The
workspace's libraries and the seven executables (`lenz`, `lenz-code`, `lenz-code-tui`, `lenz-diff`, `lenz-diff-tui`,
`lenz-sql`, `lenz-sql-tui`)
build for Windows x64, and the release workflow packages them as a portable `.zip` (no installer), as asked in
[issue #76](https://github.com/aantoniadis/lenz/issues/76). The automated checks open no window and no terminal
session: under Wine the two terminal apps open, show files and quit, and the two desktop apps cannot run (below).
Lenz SQL's two executables were added after that check and have not been opened under Wine or Windows.
Opening every app on a Windows machine is still to do.

## Verified

On Windows Server 2022 (GitHub's `windows-2022` runner, MSVC, 2026-11-29,
[run 46279349429](https://github.com/aantoniadis/lenz/actions/runs/46279349429) at `afb81c4`):

- The 11 portable write-path tests pass: atomic text, exact and raw saves through `ReplaceFileW`; refusal of a
  file changed on disk or swapped for a same-content file; hard-linked files written in place; read-only files
  refused; no-clobber renames of files and folders; create, delete and restore; private files; Git link targets.
  The first run failed 5 of them with a sharing violation, which closing this process's own handles before
  `ReplaceFileW` fixed.
- `package.sh` builds the `.zip` with no user-profile path in the executables.
- `check-package.py` on the unpacked `.zip`: every executable's `--version`; `lenz --help`, `lenz --tui --help`,
  and `lenz diff --bogus` / `lenz diff --tui --bogus` reaching the Diff apps and returning their usage error
  (exit 2). The GUI apps print through redirected output as GUI-subsystem programs.

Under Wine 11.0 (WineHQ's build, on Linux), the cross-built (`x86_64-pc-windows-gnu`) write-path tests pass
except `create_exact_never_replaces_and_returns_a_writable_identity`, whose new file reports a different identity
there than on Windows; Windows is the reference. Ubuntu's own Wine 9.0 package aborted at start-up.

## The package

`lenz-<version>-x86_64-pc-windows-msvc.zip` holds the seven `.exe` files, this README and the licences. Unpack it
anywhere and put that folder on `PATH`; keep the executables together, since `lenz` finds the others beside it.
`lenz-code` and `lenz-diff` are Windows (GUI-subsystem) programs: started from Explorer they open no console window;
started from a terminal (or by `lenz` or git) they print `--version`, `--help` and diagnostics to that terminal.
A terminal does not wait for them unless started through `lenz`, which waits for the app it starts.
The C runtime is linked in (`+crt-static`), so nothing else needs installing; `check-package.py` fails an executable
that imports `vcruntime140` or `msvcp140`. The executables are not code-signed, so SmartScreen ("Windows protected
your PC") or an antivirus may warn on first run. Check the download first, then either choose **More info → Run
anyway**, or unblock the zip before unpacking (right-click → **Properties** → **Unblock** → **OK**) so the
executables inside start without the prompt:

```powershell
certutil -hashfile lenz-<version>-x86_64-pc-windows-msvc.zip SHA256   # compare with the .sha256 file
Unblock-File lenz-<version>-x86_64-pc-windows-msvc.zip                 # PowerShell's equivalent of Unblock
```

`packaging/package.sh <version>` builds it in Git Bash on Windows with the MSVC Rust toolchain (Visual Studio's C++ build tools and Windows SDK; the README's [build steps](../README.md#diff-binaries) list them). MSVC's C compiler
cannot map source paths, so the build refuses executables that name the user profile: set `CARGO_HOME` to a folder
outside it, and keep the checkout outside it too.

## How it is checked

From Linux, with the `x86_64-pc-windows-gnu` Rust target and MinGW-w64 (Debian/Ubuntu: `gcc-mingw-w64-x86-64
g++-mingw-w64-x86-64`):

```sh
rustup target add x86_64-pc-windows-gnu
cargo clippy --workspace --locked --target x86_64-pc-windows-gnu -- -D warnings
cargo clippy -p lenz-content --tests --locked --target x86_64-pc-windows-gnu --features git-testing,write-testing,perf-probe -- -D warnings
```

`LENZ_CHECK_WINDOWS=1 scripts/ci-local.sh` runs these too; the default gate does not. The desktop
apps use GPUI's own Windows backend at the pinned version.

The target's standard library comes from rustup; a distribution's own Rust package may not ship it. On Arch Linux,
the `rust` package has no Windows target, and `rustup` replaces it:

```sh
sudo pacman -S rustup mingw-w64-gcc   # replaces the `rust` package
rustup default 1.100.1                # the version releases were validated with; `rustup update` moves it later
rustup target add x86_64-pc-windows-gnu
```

Run the Windows lint before pushing changes that touch files, processes, paths or other OS code. A release's
publisher requires the Windows package to build, so a Windows compile error that reaches `main` holds up the next
release. Without the target installed, run the release workflow's Windows-only test build (below) on the branch
before merging instead.

On Windows itself, `.github/workflows/release.yml` builds `x86_64-pc-windows-msvc` on `windows-2022`: it runs the
write-path tests in `crates/content/src/write/portable_tests.rs`, packages the `.zip`, and runs
`packaging/check-package.py` on the unpacked package (every executable's `--version`, the launcher's help and
routing). Run it for a branch from the Actions tab with **Test build only** and **Windows only**, naming the branch
as the tag.

Every crate's tests compile for Windows. About 70 tests and test helpers that exercise Unix behaviour are marked
`#[cfg(unix)]`: permission bits and owners, symlinks, raw (non-UTF-8) path bytes, and fake language servers or hooks
written as shell scripts. `.github/workflows/ci.yml`'s `windows` job (run it from the Actions tab with **Windows only**)
runs clippy and every suite on `windows-2022`, including the GUI adapter tests.

Under Wine, the cross-built `lenz-engine`, `lenz-archive` and `lenz-content` suites pass except where they need what
the Wine prefix lacks: every test that runs `git` (no Windows git installed there), and an `insta` snapshot whose
stored file Wine's mixed path separators hide.

Under Wine (WineHQ 11, Linux): the cross-built `x86_64-pc-windows-gnu` executables and the CI's MSVC zip both run.
`lenz-diff-tui` shows a comparison and `lenz-code-tui` its start screen and explorer, and both quit on `q` with
status 0; Wine's console renders their screens itself, so layout under Wine says nothing about Windows Terminal.
`lenz-code` and `lenz-diff` stop as their window opens: GPUI initializes Direct Manipulation, which Wine leaves
unimplemented (`E_NOTIMPL`). Wine 9.0 from Ubuntu's archive aborts in its own start-up; use WineHQ's packages.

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
| Per-user folders (settings, state, caches, crash reports) | Settings and themes in `%APPDATA%` (`lenz\settings.toml`, `lenz-code`), state and crash reports in `%LOCALAPPDATA%` (`lenz`, `lenz-code`), caches in `%LOCALAPPDATA%\cache`; an XDG variable that is set still overrides its folder | `~` means `%USERPROFILE%`; `HOME` is not read on Windows (Git Bash sets it to a Unix-style path). Git's own excludes file is looked up as git does, in `%USERPROFILE%\.config\git`. |
| Code font | The first installed of Lenz's monospace list, which on Windows ends with Cascadia Mono (Windows 11) and Consolas | Lenz installs no fonts, and Windows has no JetBrains Mono: the README's [Nerd Font steps](../README.md#terminal-icons-nerd-fonts) install it for the desktop apps and the terminal apps' icons alike. |
| Terminal keyboard protocol | Not requested | crossterm refuses the enhanced keyboard protocol on Windows' console API; keys come from the console's own events. Whether double Shift (the command palette) sees bare Shift presses there is unverified. |

## Not available yet

- **Integrated terminal** (Lenz Code): Linux and macOS only, as before. Opening a terminal tab says so.
- **PostgreSQL syntax checking**: `pg_parse` builds libpg_query with `make` and a Unix Makefile, which an MSVC
  build cannot do, so it is left out. The check reports itself unavailable. The formatter's syntax guard parses with
  sqlparser's PostgreSQL dialect instead. Restoring it needs a patched build script or another libpg_query binding.
- **Recoverable deletion**: Lenz's trash is the freedesktop one. Windows (like macOS) offers permanent deletion
  only; the Recycle Bin is not used.
- **Application icon and installer integration**: the executables carry no icon resource and nothing is added to
  the Start menu.

## Unverified

Everything at runtime beyond the checks above, in particular `ReplaceFileW` behaviour while other
programs hold the file open, console output of the GUI apps started directly from a terminal, `\\?\`
paths from `fs::canonicalize` appearing in the interface or failing comparisons with non-canonical paths, GPUI
rendering and input, crossterm in Windows Terminal and the classic console, language-server installation and
launch, the git lookup, and all performance figures.
