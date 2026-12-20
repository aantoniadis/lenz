#!/usr/bin/env python3
"""Removes build output that no build has written for a while. Cargo never does: each set of features, each profile and each
version of a dependency or the compiler leaves a copy of its own in `target/`.

Lenz's own crates and the incremental cache go after a day, dependencies after two weeks. What is still in use is built again.
The gate (`scripts/ci-local.sh`) runs this at its end. Programs, and anything else in `target/`, stay.

shortcut: knows the layout of Cargo 1.100 (`build/<package>/<hash>/`); with another it removes only the incremental cache.
"""
import contextlib
import fcntl
import json
import os
from pathlib import Path
import shutil
import subprocess
import time

ROOT = Path(__file__).resolve().parent.parent
DAY = 86400
OWN, OTHER = DAY, 14 * DAY


def look(folder):
    """The space a folder takes, and when a file in it was last written."""
    size, last = 0, folder.lstat().st_mtime if not any(folder.iterdir()) else 0
    for at, _, files in os.walk(folder):
        for name in files:
            stat = os.lstat(os.path.join(at, name))
            size, last = size + stat.st_blocks * 512, max(last, stat.st_mtime)
    return size, last


def folders(at):
    return [f for f in at.iterdir() if f.is_dir() and not f.is_symlink()] if at.is_dir() else []


def clean(target, own, now):
    """Removes the old output in `target`: the bytes freed, and the profiles a build was using."""
    freed, busy = 0, []
    for profile in [f for top in folders(target) for f in (top, *folders(top)) if (f / 'build').is_dir() or (f / 'incremental').is_dir()]:
        with contextlib.ExitStack() as held:
            try:
                for lock in ('.cargo-build-lock', '.cargo-lock'):
                    if (profile / lock).exists():
                        fcntl.flock(held.enter_context(open(profile / lock, 'r+')), fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                busy.append(str(profile.relative_to(target)))
                continue
            units = [(unit, OWN if package.name in own else OTHER) for package in folders(profile / 'build') for unit in folders(package)]
            for folder, age in units + [(f, OWN) for f in folders(profile / 'incremental')]:
                size, last = look(folder)
                if last < now - age:
                    shutil.rmtree(folder)
                    freed += size
    return freed, busy


def main():
    metadata = subprocess.run(['cargo', 'metadata', '--no-deps', '--format-version', '1', '--locked'], cwd=ROOT, check=True, capture_output=True)
    freed, busy = clean(ROOT / 'target', {p['name'] for p in json.loads(metadata.stdout)['packages']}, time.time())
    print(f'old build output: {freed / 2**30:.1f} GB removed' + (f'; left alone, a build is running: {", ".join(busy)}' if busy else ''))


if __name__ == '__main__':
    main()
