"""Each budget owns its crates' sites; one clippy run serves all of them."""
import contextlib
import importlib.util
import io
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location('panic_sites', Path(__file__).with_name('panic-sites.py'))
sites = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sites)


def diagnostics(paths, lint='unwrap_used'):
    return '\n'.join(json.dumps({'message': {
        'code': {'code': f'clippy::{lint}'},
        'spans': [{'is_primary': True, 'file_name': path, 'line_start': 1, 'column_start': 1}],
    }}) for path in paths)


def clippy(paths):
    return patch.object(sites.subprocess, 'run', return_value=SimpleNamespace(stdout=diagnostics(paths)))


class BudgetTests(unittest.TestCase):
    def test_every_site_belongs_to_the_budget_that_owns_its_crate(self):
        for path, budget in [
            ('crates/code-core/src/session.rs', 'code'), ('crates/code-gui/src/lib.rs', 'code'),
            ('crates/code-tui/src/app.rs', 'code-tui'),
            ('crates/sql-core/src/a.rs', 'sql'), ('crates/sql-gui/src/a.rs', 'sql'), ('crates/sql-tui/src/a.rs', 'sql'),
            ('crates/app/src/a.rs', 'diff'), ('crates/tui/src/a.rs', 'diff'), ('crates/content/src/a.rs', 'diff'),
            ('crates/gpui/src/a.rs', 'diff'), ('crates/engine/src/a.rs', 'diff'), ('crates/a-new-crate/src/a.rs', 'diff'),
        ]:
            with self.subTest(path=path), clippy([path]):
                counts = sites.current()
                self.assertEqual({b: n['unwrap_used'] for b, n in counts.items() if n['unwrap_used']}, {budget: 1})

    def test_one_run_over_the_whole_workspace_counts_each_site_once(self):
        with clippy(['crates/engine/src/a.rs'] * 2) as run:
            self.assertEqual(sites.current()['diff']['unwrap_used'], 1, 'a library and its binary report a site twice')
        run.assert_called_once()
        command = run.call_args.args[0]
        self.assertIn('--workspace', command)
        self.assertNotIn('--exclude', command)
        self.assertIn('--lib', command, 'code-tui has a library target too')
        self.assertIn('--bins', command)

    def check(self, arguments, paths, allowed):
        """main()'s exit code and output, with every budget allowed `allowed` unwraps."""
        with tempfile.TemporaryDirectory() as tmp, clippy(paths), \
                patch.object(sites, 'BASELINE', Path(tmp)/'panic-sites.txt'), \
                patch.object(sites.sys, 'argv', ['panic-sites.py', *arguments]), \
                contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()):
            for budget in sites.BUDGETS:
                sites.baseline_path(budget).write_text(f'unwrap_used {allowed}\n')
            code = sites.main()
            return code, out.getvalue(), {b: sites.baseline_path(b).read_text() for b in sites.BUDGETS}

    def test_any_budget_over_its_baseline_fails_the_check(self):
        for path in ['crates/engine/src/a.rs', 'crates/code-gui/src/a.rs', 'crates/code-tui/src/a.rs', 'crates/sql-core/src/a.rs']:
            with self.subTest(path=path):
                self.assertEqual(self.check([], [path], allowed=0)[0], 1)
                self.assertEqual(self.check([], [path], allowed=1)[0], 0)

    def test_a_named_budget_is_checked_and_updated_alone(self):
        self.assertEqual(self.check(['--sql'], ['crates/code-gui/src/a.rs'], allowed=0)[0], 0)
        _, _, files = self.check(['--sql', '--update'], ['crates/sql-core/src/a.rs'], allowed=5)
        self.assertIn('unwrap_used 1\n', files.pop('sql'))
        self.assertEqual(set(files.values()), {'unwrap_used 5\n'})

    def test_an_unknown_argument_is_refused_before_clippy_runs(self):
        self.assertEqual(self.check(['--cod'], [], allowed=0)[0], 2)


if __name__ == '__main__':
    unittest.main()
