import fcntl
import importlib.util
import os
from pathlib import Path
import tempfile
import time
import unittest

SPEC = importlib.util.spec_from_file_location('clean_target', Path(__file__).with_name('clean-target.py'))
clean_target = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(clean_target)

DAY = 86400


class CleanTarget(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.target = Path(folder.name) / 'target'
        self.now = time.time()

    def written(self, name, days):
        file = self.target / name
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_bytes(b'x' * 5000)
        os.utime(file, (self.now - days * DAY,) * 2)
        return file

    def clean(self):
        return clean_target.clean(self.target, {'code-core'}, self.now)

    def test_old_output_goes_and_the_rest_stays(self):
        gone = [self.written('debug/build/code-core/aa/out/lib.rlib', 2), self.written('debug/incremental/code_core-1/s-1/dep.bin', 2),
                self.written('release/build/gpui/bb/out/lib.rlib', 15), self.written('x86_64-pc-windows-gnu/debug/build/code-core/cc/out/lib.rlib', 2)]
        kept = [self.written('debug/build/code-core/dd/out/lib.rlib', .5), self.written('debug/incremental/code_core-2/s-1/dep.bin', .5),
                self.written('release/build/gpui/ee/out/lib.rlib', 13), self.written('debug/lenz-code', 30), self.written('try/lenz-code-1', 30)]
        # One new file keeps its unit whole.
        kept += [self.written('debug/build/code-core/ff/out/old.o', 30), self.written('debug/build/code-core/ff/out/new.o', .1)]
        freed, busy = self.clean()
        self.assertEqual([f for f in gone if f.exists()], [])
        self.assertEqual([f for f in kept if not f.exists()], [])
        self.assertGreaterEqual(freed, 4 * 5000)
        self.assertEqual(busy, [])

    def test_a_running_build_is_left_alone(self):
        old = self.written('debug/build/code-core/aa/out/lib.rlib', 2)
        with open(self.written('debug/.cargo-build-lock', 0), 'r+') as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            self.assertEqual(self.clean(), (0, ['debug']))
            self.assertTrue(old.exists())
        self.assertGreater(self.clean()[0], 0)

    def test_a_link_is_not_followed(self):
        outside = self.target.parent / 'outside'
        outside.mkdir()
        (outside / 'file').write_text('kept')
        os.utime(outside / 'file', (self.now - 30 * DAY,) * 2)
        (self.target / 'debug/build/code-core').mkdir(parents=True)
        (self.target / 'debug/build/code-core/aa').symlink_to(outside)
        self.clean()
        self.assertEqual((outside / 'file').read_text(), 'kept')

    def test_nothing_built_is_nothing_to_do(self):
        self.assertEqual(self.clean(), (0, []))


if __name__ == '__main__':
    unittest.main()
