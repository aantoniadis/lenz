# Contributing

Checks run locally: `scripts/ci-local.sh` runs clippy with warnings as errors, the panic-site ratchet, every test suite and the release size check (`--old-git` adds the git 2.30 tests in podman or docker). Enable it before every push with `git config core.hooksPath .githooks`. `python3 scripts/capture-screenshots.py --xvfb /path/to/Xvfb` regenerates the Diff screenshots (Catppuccin Mocha) on a private display, from disposable demo files. Add `--code`, `--code-tui`, `--sql` and `--sql-tui`, each with its release executable, for Lenz Code and Lenz SQL, and `--only NAME…` to take some of them.

On Linux, local CI runs under a child-reaping supervisor so detached tools cannot
accumulate exited processes when the container's PID 1 does not reap them. Fixture
Git commands keep maintenance synchronous. For an individual validation command,
use `python3 scripts/reap-children.py -- <command>`. It reports collected orphaned
children and fails if lingering processes require forced cleanup; see the
[process cleanup guide](docs/benchmarking.md#validation-process-cleanup).
