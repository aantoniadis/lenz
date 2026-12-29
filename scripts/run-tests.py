#!/usr/bin/env python3
"""Build a selection of test programs once, then run them side by side.

    python3 scripts/run-tests.py --workspace --locked --features lenz/gui-test

`cargo test` runs one test program at a time, and many of Lenz's tests wait (for a server, a file watch, a debounce)
rather than compute, so most cores idle. The arguments go to `cargo test --no-run`; each program then runs as cargo
runs it, from its package's folder with cargo's variables. Every program finishes even when one fails, and a failed
program's output is printed in full. Documentation tests are not run: `cargo test --doc` does that.

The programs' temporary files go to one folder, which is removed at the end: a save that ends after its test makes the
test's removed folder again, about a thousand times in a full run.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor, as_completed
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

RESULT = re.compile(r'^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored', re.M)


def programs(messages):
    """The test programs in cargo's JSON messages, (label, executable, package folder), and the fake language server."""
    found, server = [], None
    for line in messages.splitlines():
        record = json.loads(line) if line.startswith('{') else {}
        if record.get('reason') != 'compiler-artifact' or not record.get('executable'):
            continue
        if record['target']['name'] == 'fake_lsp' and record['target']['kind'] == ['example'] and not record['profile']['test']:
            server = record['executable']
        if record['profile']['test']:
            folder = Path(record['manifest_path']).parent
            target = record['target']
            found.append((f"{folder.name} {'/'.join(target['kind'])} {target['name']}", Path(record['executable']), folder))
    return found, server


def run(program, arguments, extra):
    label, executable, folder = program
    env = dict(os.environ, CARGO_MANIFEST_DIR=str(folder), **extra)
    started = time.monotonic()
    done = subprocess.run([executable, *arguments], cwd=folder, env=env, stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors='replace')
    return label, done.returncode, done.stdout, time.monotonic() - started


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter,
                                     usage='%(prog)s [--programs N] [cargo test options] [-- test program options]', allow_abbrev=False)
    parser.add_argument('--programs', type=int, default=2, help='test programs to run at once (default: %(default)s)')
    arguments = sys.argv[1:]
    split = arguments.index('--') if '--' in arguments else len(arguments)
    options, selection = parser.parse_known_args(arguments[:split])
    passed = arguments[split + 1:]

    built = subprocess.run(['cargo', 'test', '--no-run', *selection, '--message-format=json-render-diagnostics'],
                           stdout=subprocess.PIPE, text=True)
    if built.returncode:
        return built.returncode
    # The largest programs have the most tests: started first, none is left to run alone at the end.
    found, server = programs(built.stdout)
    found.sort(key=lambda p: -p[1].stat().st_size)
    if not found:
        print('no test programs were built', file=sys.stderr)
        return 1

    # code-core's test_profile::fake_lsp: tests that start the fake language server need not build it again.
    extra = {'LENZ_FAKE_LSP': server} if server else {}
    started, failed, total = time.monotonic(), [], [0, 0, 0]
    # A short name: tests make sockets in it, and a socket's path has room for about a hundred bytes.
    with tempfile.TemporaryDirectory(prefix='lz', ignore_cleanup_errors=True) as scratch, ThreadPoolExecutor(options.programs) as pool:
        extra['TMPDIR'] = scratch
        for done in as_completed([pool.submit(run, program, passed, extra) for program in found]):
            label, code, output, seconds = done.result()
            counts = [sum(map(int, column)) for column in zip(*RESULT.findall(output))] or [0, 0, 0]
            total = [a + b for a, b in zip(total, counts)]
            print(f"{'ok    ' if code == 0 else 'FAILED'} {label:44} {counts[0]:5} passed {counts[2]:4} ignored {seconds:7.1f} s", flush=True)
            if code:
                failed.append(label)
                print(f'{output}\n{label}: exit status {code}', flush=True)
    print(f'{len(found)} test programs in {time.monotonic() - started:.1f} s: '
          f'{total[0]} passed, {total[1]} failed, {total[2]} ignored')
    for label in failed:
        print(f'FAILED {label}')
    return 1 if failed else 0


if __name__ == '__main__':
    sys.exit(main())
