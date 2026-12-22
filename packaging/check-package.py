#!/usr/bin/env python3
"""Check an unpacked, owned release package without opening windows or a terminal."""
import argparse
from pathlib import Path
import subprocess
import sys


APPS = ['lenz', 'lenz-code', 'lenz-code-tui', 'lenz-diff', 'lenz-diff-tui', 'lenz-sql', 'lenz-sql-tui']


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('directory', type=Path)
    parser.add_argument('version')
    args = parser.parse_args()
    directory = args.directory.resolve(strict=True)

    suffix = '.exe' if sys.platform == 'win32' else ''

    def run(name, flags, status=0, text=None):
        command = [str(directory / (name + suffix)), *flags]
        result = subprocess.run(command, capture_output=True, text=True, timeout=20)
        output = result.stdout + result.stderr
        if result.returncode != status or text is not None and text not in output:
            raise RuntimeError(f'{command}: exit {result.returncode}, expected {status}; {output}')
        print(f'passed: {name} {" ".join(flags)}')

    for name in APPS:
        run(name, ['--version'], text=args.version)
    run('lenz', ['--help'], text='Usage: lenz [file-or-folder]')
    run('lenz', ['--tui', '--help'], text='Usage: lenz --tui')
    run('lenz', ['diff', '--bogus'], status=2, text='usage: lenz diff')
    run('lenz', ['diff', '--tui', '--bogus'], status=2, text='usage: lenz diff --tui')
    run('lenz', ['sql', '--help'], text='Usage: lenz-sql')
    run('lenz', ['sql', '--tui', '--help'], text='Usage: lenz-sql-tui')
    run('lenz', ['sql', '--bogus'], status=2, text='Usage: lenz-sql')
    run('lenz', ['sql', '--tui', '--bogus'], status=2, text='Usage: lenz-sql-tui')
    if sys.platform == 'win32':
        # A fresh Windows has no Visual C++ Redistributable: no executable may import its runtime DLLs.
        for name in APPS:
            data = (directory / (name + suffix)).read_bytes().lower()
            for dll in (b'vcruntime140', b'msvcp140'):
                if dll in data:
                    raise RuntimeError(f'{name}{suffix} imports {dll.decode()}.dll, which a fresh Windows lacks')
        print('passed: no Visual C++ runtime DLL imported')
    if sys.platform == 'darwin':
        for app in ('Lenz', 'Lenz Diff', 'Lenz SQL'):
            subprocess.run(['codesign', '-v', '--strict', str(directory / f'{app}.app')], check=True)
        print('passed: strict macOS bundle signatures')


if __name__ == '__main__':
    main()
