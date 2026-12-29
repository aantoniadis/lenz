"""The test runner builds once, runs every program as cargo would, and never hides a failure."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

RUNNER = Path(__file__).with_name('run-tests.py')
PASSED = 'echo "test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out"'


@unittest.skipIf(os.name == 'nt', 'the stand-ins are shell scripts')
class RunTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()

    def script(self, path, body):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(f'#!/bin/sh\n{body}\n')
        path.chmod(0o755)
        return path

    def run_with(self, programs, *arguments, cargo_status=0):
        """Runs the runner with a cargo that reports these programs ({crate: shell body})."""
        records = [{'reason': 'build-finished', 'success': True}]
        for crate, body in programs.items():
            executable = self.script(self.root/crate/'program', body)
            records.append({'reason': 'compiler-artifact', 'manifest_path': str(self.root/crate/'Cargo.toml'),
                            'profile': {'test': True}, 'target': {'name': crate, 'kind': ['lib']}, 'executable': str(executable)})
        # What a test build also reports and must not run: a library, and the programs that tests start.
        records.append(dict(records[-1], profile={'test': False}, executable=str(self.script(self.root/'app', f'touch {self.root}/ran-app'))))
        records.append(dict(records[-1], executable=None))
        records.append(dict(records[-1], target={'name': 'fake_lsp', 'kind': ['example']}, executable=str(self.root/'examples/fake_lsp')))
        messages = self.root/'messages'
        messages.write_text('\n'.join(map(json.dumps, records)))
        self.script(self.root/'bin/cargo', f'echo "$@" >> {self.root}/cargo-calls\ncat {messages}\nexit {cargo_status}')
        env = dict(os.environ, PATH=f"{self.root/'bin'}{os.pathsep}{os.environ['PATH']}")
        return subprocess.run([sys.executable, str(RUNNER), *arguments], env=env, capture_output=True, text=True, timeout=20)

    def test_builds_once_and_runs_each_program_from_its_package(self):
        record = f'echo "$PWD $CARGO_MANIFEST_DIR $@" >> {self.root}/runs\n{PASSED}'
        done = self.run_with({'one': record, 'two': record}, '--workspace', '--locked', '--', '--skip', 'slow')
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        self.assertEqual((self.root/'cargo-calls').read_text(), 'test --no-run --workspace --locked --message-format=json-render-diagnostics\n')
        self.assertEqual(sorted((self.root/'runs').read_text().splitlines()),
                         [f'{self.root/c} {self.root/c} --skip slow' for c in ('one', 'two')])
        self.assertIn('4 passed, 0 failed, 2 ignored', done.stdout)
        self.assertFalse((self.root/'ran-app').exists(), 'only test programs run')

    def test_the_fake_language_server_of_this_build_is_handed_to_the_tests(self):
        self.assertEqual(self.run_with({'one': f'[ "$LENZ_FAKE_LSP" = {self.root}/examples/fake_lsp ] || exit 1; {PASSED}'}).returncode, 0)

    def test_what_the_programs_leave_in_their_temporary_folder_is_removed(self):
        done = self.run_with({'one': f'echo "$TMPDIR" > {self.root}/where; mkdir "$TMPDIR/left"; {PASSED}'})
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        where = Path((self.root/'where').read_text().strip())
        self.assertNotEqual(where, Path(tempfile.gettempdir()))
        self.assertFalse(where.exists())

    def test_programs_run_at_the_same_time(self):
        # Each waits for the other to have started; one at a time, both would give up.
        meet = lambda me, other: (f'touch {self.root}/{me}; for _ in $(seq 100); do [ -e {self.root}/{other} ] && {{ {PASSED}; exit 0; }}; '
                                  'sleep .05; done; exit 1')
        self.assertEqual(self.run_with({'one': meet('a', 'b'), 'two': meet('b', 'a')}).returncode, 0)

    def test_a_failure_is_shown_in_full_and_the_other_programs_still_finish(self):
        done = self.run_with({'bad': 'echo the reason; echo the panic >&2; exit 101', 'good': f'sleep .3; {PASSED}'}, '--programs', '1')
        self.assertEqual(done.returncode, 1)
        for text in ('the reason', 'the panic', 'bad: exit status 101', 'FAILED bad lib bad', '2 passed'):
            self.assertIn(text, done.stdout)

    def test_a_program_that_dies_without_a_result_fails_the_run(self):
        self.assertEqual(self.run_with({'crash': 'kill -SEGV $$'}).returncode, 1)

    def test_a_failed_build_runs_nothing(self):
        done = self.run_with({'one': f'touch {self.root}/ran'}, cargo_status=101)
        self.assertEqual(done.returncode, 101)
        self.assertFalse((self.root/'ran').exists())

    def test_no_test_programs_is_a_failure(self):
        done = self.run_with({})
        self.assertEqual(done.returncode, 1)
        self.assertIn('no test programs', done.stderr)


if __name__ == '__main__':
    unittest.main()
