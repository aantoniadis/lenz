# Contributing

Checks run locally: `scripts/ci-local.sh` runs clippy with warnings as errors, the panic-site ratchet and every test suite (before a release, `--release` adds the release builds and the size check; `--old-git` adds the git 2.30 tests in podman or docker). It prints the time at each step, and builds the tests once, for one selection of features, then runs two test programs at a time (`scripts/run-tests.py`). Enable it before every push with `git config core.hooksPath .githooks`. `python3 scripts/capture-screenshots.py --xvfb /path/to/Xvfb` regenerates the Diff screenshots (Catppuccin Mocha) on a private display, from disposable demo files. Add `--code`, `--code-tui`, `--sql` and `--sql-tui`, each with its release executable, for Lenz Code and Lenz SQL, and `--only NAME…` to take some of them.

A test that waits sleeps a millisecond between looks (`thread::sleep`, not `yield_now`), up to a deadline that leaves room for a
busy machine. To walk down a menu in a window test, use `press_times("down", n)`: it draws once, not after each key.

On Linux, local CI runs under a child-reaping supervisor so detached tools cannot
accumulate exited processes when the container's PID 1 does not reap them. Fixture
Git commands keep maintenance synchronous. For an individual validation command,
use `python3 scripts/reap-children.py -- <command>`. It reports collected orphaned
children and fails if lingering processes require forced cleanup; see the
[process cleanup guide](docs/benchmarking.md#validation-process-cleanup).

Lenz installs exact versions of language servers and debuggers, listed in `crates/code-core/src/semantics/installer/recipes.rs`.
`python3 scripts/tool-versions.py` compares them with the newest ones; run it before a release. It changes nothing. A newer version goes into
the table, with its size and SHA-256, after the tests with the real tool passed (`READER_RUST_ANALYZER=… cargo test --release
-p code-core --test providers -- --ignored real_rust`, and the like).
