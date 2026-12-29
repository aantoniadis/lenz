import contextlib
import importlib.util
import io
from pathlib import Path
import re
import unittest
from unittest import mock

SPEC = importlib.util.spec_from_file_location('tool_versions', Path(__file__).with_name('tool-versions.py'))
tool_versions = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(tool_versions)


class ToolVersions(unittest.TestCase):
    def run_with(self, fetch):
        """What the script prints and returns when `fetch` answers for the network."""
        out = io.StringIO()
        with mock.patch.object(tool_versions, 'fetch', fetch), contextlib.redirect_stdout(out):
            code = tool_versions.main()
        return code, [line.split() for line in out.getvalue().splitlines()]

    def test_every_recipe_is_read(self):
        text = tool_versions.TABLE.read_text()
        table = text[text.index('pub static RECIPES'):]
        names = re.findall(r'^    \("([\w-]+)", Recipe::', table, re.M)
        self.assertGreater(len(names), 10)
        code, lines = self.run_with(lambda url: '{"version": "9.9.9", "Version": "v9.9.9", "tag_name": "v9.9.9"} <release>9.9.9</release> milestones/1.9.0 milestones/1.10.0')
        self.assertEqual((code, list(dict.fromkeys(line[0] for line in lines))), (0, names))
        for name, pinned, newest in ((line[0], line[-2], line[-1]) for line in lines):
            self.assertIn(pinned, table, name)
            self.assertEqual(newest, '1.10.0' if name == 'jdtls' else '9.9.9', name)
        self.assertIn(['typescript-language-server', 'typescript', '6.0.3', '9.9.9'], lines)

    def test_an_unreachable_source_is_said_and_the_rest_listed(self):
        def fetch(url):
            if 'eclipse.org' in url:
                raise OSError('no route')
            if 'rubygems' in url:
                return '{}'
            return '{"version": "1.0.0", "Version": "v1.0.0", "tag_name": "1.0.0"} <release>1.0.0</release>'
        code, lines = self.run_with(fetch)
        newest = {line[0]: ' '.join(line[2:]) for line in lines if line[0] != 'typescript-language-server'}
        self.assertEqual((code, newest['jdtls'], newest['delve'], newest['pyright']), (1, 'unknown: no route', '1.0.0', '1.0.0'))
        self.assertTrue(newest['ruby-lsp'].startswith('unknown: '), newest['ruby-lsp'])


if __name__ == '__main__':
    unittest.main()
