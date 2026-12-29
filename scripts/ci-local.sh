#!/usr/bin/env bash
# The CI checks, run locally (GitHub Actions is not used: no minutes). The pre-push hook in .githooks runs it.
#   scripts/ci-local.sh            # lint, panic-site ratchet, tests with the GUI adapters'
#   scripts/ci-local.sh --release  # also the release builds and the size limit: before each release, not each push
#   LENZ_CHECK_WINDOWS=1 scripts/ci-local.sh  # also lint the Windows build (docs/windows.md: Rust target, MinGW-w64)
#   scripts/ci-local.sh --old-git  # also the core tests against git 2.30 (Debian bullseye) in podman or docker
#   LENZ_CHECK_POSTGRES=1 scripts/ci-local.sh  # also Lenz SQL against a disposable PostgreSQL container (docker,
#                                              openssl) and the OS keyring on a private Secret Service bus
# Skip once with `git push --no-verify`.
set -euo pipefail
cd "$(dirname "$0")/.."
release=0 old_git=0
for option in "$@"; do
    case $option in
        --release) release=1 ;;
        --old-git) old_git=1 ;;
        *) echo "ci-local.sh: unknown option: $option (--release, --old-git)" >&2; exit 2 ;;
    esac
done
# Keep detached fixture/tool children owned even in containers whose PID 1 does not reap.
if [[ $(uname) == Linux && ${LENZ_VALIDATION_SUPERVISOR_PID:-} != "$PPID" ]]; then
    exec python3 scripts/reap-children.py -- "$PWD/scripts/ci-local.sh" "$@"
fi
step() { printf '\n== %s (%d s so far)\n' "$*" "$SECONDS"; }
# The one selection of packages and features for linting the adapters' tests and for every test. A crate is built
# again for each other selection (`-p`, another feature), with all of its dependencies whose features that changes.
adapters=(--workspace --locked --features lenz/gui-test,code-gui/test-support,code-tui/gui-test,sql-tui/gui-test)
# gpui compiles Metal shaders; the Command Line Tools have no `metal`, so fall back to an installed Xcode.
if [[ $(uname) == Darwin && -z ${DEVELOPER_DIR:-} ]] && ! xcrun -find metal > /dev/null 2>&1 \
        && [[ -d /Applications/Xcode.app/Contents/Developer ]]; then
    export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
fi

step "clippy, warnings as errors"
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy "${adapters[@]}" --all-targets -- -D warnings
if [[ ${LENZ_CHECK_WINDOWS:-} == 1 ]]; then
    step "Windows x64 lint (docs/windows.md)"
    cargo clippy --workspace --locked --target x86_64-pc-windows-gnu -- -D warnings
    cargo clippy -p lenz-content --tests --locked --target x86_64-pc-windows-gnu --features git-testing,write-testing,perf-probe -- -D warnings
fi
step "Lenz Code and Lenz SQL without AI features"
cargo clippy -p code-gui -p code-tui -p sql-gui -p sql-tui --no-default-features --locked -- -D warnings
step "panic-prone sites"
python3 scripts/panic-sites.py
step "tests, with the GUI adapters'"
python3 scripts/run-tests.py "${adapters[@]}"
cargo test "${adapters[@]}" --doc
# They read the whole process's memory, which concurrent tests' allocations skew. (All are lenz-content's.)
cargo test "${adapters[@]}" --lib -- --ignored --exact --test-threads=1 \
    memory_probe::tests::footprint_counts_live_heap_not_freed_pages \
    highlight::tests::concurrent_parses_return_the_trees_memory_to_the_system \
    highlight::tests::declaration_extraction_returns_the_trees_memory_to_the_system \
    highlight::tests::fold_parses_return_the_trees_memory_to_the_system \
    highlight::tests::selection_steps_return_the_trees_memory_to_the_system \
    syntax_arena::tests::ending_a_scope_returns_touched_pages
if [[ ${LENZ_CHECK_POSTGRES:-} == 1 ]]; then
    step "Lenz SQL: PostgreSQL in a disposable container, the keyring on a private bus"
    LENZ_PG_TESTS=1 cargo test -p sql-core --lib --locked postgres::
    scripts/sql-keyring-test.sh
fi
step "collector tests"
python3 -m unittest discover -s scripts -p 'test_*.py'
if [[ $release == 1 ]]; then
    step "standalone terminal release builds (without GUI features)"
    cargo build --release --locked -p lenz-tui -p code-tui -p sql-tui
    step "release build and stripped size (≤ 90,000,000 bytes)"
    cargo build --release --locked -p lenz
    stripped=$(mktemp)
    trap 'rm -f "$stripped"' EXIT
    strip -o "$stripped" target/release/lenz
    size=$(wc -c < "$stripped")
    echo "stripped lenz: $size bytes"
    test "$size" -le 90000000
fi

if [[ $old_git == 1 ]]; then
    step "core tests on git 2.30 (Debian bullseye)"
    engine=$(command -v podman || command -v docker)
    # bullseye is past end of life: use the image's pinned snapshot of the archive. Build output stays in a volume, and
    # the copy of the source leaves out the host's ignored output (.gitignore's directories), target/ above all.
    "$engine" run --init --rm -v "$PWD:/src:ro" -v lenz-old-git-target:/target -e CARGO_TARGET_DIR=/target debian:bullseye bash -euo pipefail -c '
        sed -i -e "s|^deb |# deb |" -e "s|^# deb http://snapshot|deb http://snapshot|" /etc/apt/sources.list
        apt-get -qq -o Acquire::Check-Valid-Until=false update
        apt-get -qq install -y git curl build-essential pkg-config libxkbcommon-x11-dev libwayland-dev \
            libfontconfig-dev libx11-xcb-dev libvulkan1 libglib2.0-dev libzstd-dev > /dev/null
        git --version | grep -F "git version 2.30."
        curl -sSf https://sh.rustup.rs | sh -s -- -y -q --profile minimal > /dev/null
        mkdir /work && tar -C /src --exclude=./target --exclude=./perf-results --exclude=./.scratch --exclude=__pycache__ -cf - . \
            | tar -x -C /work
        cd /work && "$HOME/.cargo/bin/cargo" test -p lenz --locked'
fi
step "old build output"
python3 scripts/clean-target.py
printf '\nAll local CI checks passed.\n'
if [[ $release == 0 ]]; then echo 'Release builds and the size limit not checked: before a release, run with --release.'; fi
