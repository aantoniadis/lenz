"""Exercise the real packaging script without compiling Rust or touching user files."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import unittest


# Each installed executable and the Cargo executable it is built as.
SHIPPED = [('lenz', 'lenz-launcher'), ('lenz-code', 'lenz-code'), ('lenz-code-tui', 'lenz-code-tui'),
           ('lenz-diff', 'lenz'), ('lenz-diff-tui', 'lenz-tui'), ('lenz-sql', 'lenz-sql'), ('lenz-sql-tui', 'lenz-sql-tui')]

ICONS = ['assets/lenz-code.png', 'assets/lenz-diff.png', 'assets/lenz-sql.png']
# Each macOS bundle with its main executable, icon and the executables in it.
BUNDLES = {'Lenz': ('lenz', 'lenz-code', ['lenz', 'lenz-code', 'lenz-code-tui', 'lenz-diff-tui', 'lenz-sql-tui']),
           'Lenz Diff': ('lenz-diff', 'lenz-diff', ['lenz-diff']), 'Lenz SQL': ('lenz-sql', 'lenz-sql', ['lenz-sql'])}


class PackageTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='lenz-package-')
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        (self.root / 'packaging').mkdir()
        # The macOS default build folder is in the shared /tmp: the copy uses one in this test's folder instead, so no
        # test creates, checks or plants anything at the real one.
        script = (Path(__file__).resolve().parents[1] / 'packaging/package.sh').read_text()
        self.assertEqual(script.count('/tmp/lenz-dist'), 1)
        (self.root / 'shared-tmp').mkdir()
        self.dist = self.root / 'shared-tmp/lenz-dist'
        (self.root / 'packaging/package.sh').write_text(script.replace('/tmp/lenz-dist', str(self.dist)))
        for name in ['README.md', 'LICENSE-MIT', 'LICENSE-THEMES', 'LICENSE-FONTS', 'LICENSE-BUN', 'crates/engine/LICENSE', 'crates/engine/NOTICE',
                     'packaging/lenz.desktop', 'packaging/lenz-diff.desktop', 'packaging/lenz-sql.desktop', *ICONS, *(icon.replace('.png', '.icns') for icon in ICONS)]:
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(name)
        stale = self.root / 'target/dist/lenz'
        stale.parent.mkdir(parents=True)
        stale.write_bytes(b'stale executable')
        self.tools = self.root / 'tools'
        self.tools.mkdir()
        self.artifact = self.root / 'custom target/x86_64-test-linux-gnu/dist/lenz'
        self.env = os.environ.copy()
        self.env.update(PATH=str(self.tools) + os.pathsep + self.env['PATH'],
                        CARGO_TARGET_DIR=str(self.root / 'custom target'),
                        CARGO_BUILD_TARGET='aarch64-other-target',
                        LENZ_TEST_ARTIFACT=str(self.artifact), LENZ_TEST_CALLS=str(self.root / 'calls.json'))
        self.fake_rustc('x86_64-test-linux-gnu')
        self.fake('git', "print('974d7df')")
        self.fake('cargo', '''import json, os, pathlib, sys
calls = pathlib.Path(os.environ['LENZ_TEST_CALLS'])
calls.write_text(json.dumps((json.loads(calls.read_text()) if calls.exists() else []) + [sys.argv[1:]]))
pathlib.Path(os.environ['LENZ_TEST_CALLS']).with_name('flags.json').write_text(json.dumps({k: os.environ.get(k) for k in ('RUSTFLAGS', 'CFLAGS', 'CXXFLAGS', 'CARGO_TARGET_DIR')}))
package = sys.argv[sys.argv.index('-p') + 1]
# Cargo names an executable by its bin target, not its package.
name = {'code-gui': 'lenz-code', 'code-tui': 'lenz-code-tui', 'sql-gui': 'lenz-sql', 'sql-tui': 'lenz-sql-tui'}.get(package, package)
artifact = pathlib.Path(os.environ['LENZ_TEST_ARTIFACT']).with_name(name)
artifact.parent.mkdir(parents=True, exist_ok=True)
artifact.write_bytes(b'fresh ' + name.encode())
artifact.chmod(0o755)  # as Cargo leaves it
if not os.environ.get('LENZ_TEST_SKIP_ARTIFACT'):
    print(json.dumps({'reason': 'compiler-artifact', 'target': {'name': name, 'kind': ['bin']}, 'executable': str(artifact)}))
print(json.dumps({'reason': 'build-finished', 'success': True}))''')

    def fake(self, name, body):
        path = self.tools / name
        path.write_text('#!/usr/bin/env python3\n' + body + '\n')
        path.chmod(0o755)

    def fake_rustc(self, host):
        self.fake('rustc', f"import sys; print('/rustup/toolchain' if '--print' in sys.argv else 'host: {host}')")

    def package(self, version='0.2.0'):
        return subprocess.run(['bash', 'packaging/package.sh', version], cwd=self.root,
                              env=self.env, capture_output=True, text=True)

    def test_packages_reported_artifact_and_explicit_host_target(self):
        result = self.package('0.2.0-rc.1+test')
        self.assertEqual(result.returncode, 0, result.stderr)
        name = 'lenz-0.2.0-rc.1+test-x86_64-test-linux-gnu'
        with tarfile.open(self.root / 'target/package' / (name + '.tar.gz')) as archive:
            for installed, executable in SHIPPED:
                self.assertEqual(archive.extractfile(f'{name}/{installed}').read(), b'fresh ' + executable.encode())
                self.assertTrue(archive.getmember(f'{name}/{installed}').mode & 0o111, installed)
            self.assertFalse([n for n in archive.getnames() if n.endswith('/lenz-tui')], 'no old terminal name')
            self.assertEqual(archive.extractfile(name + '/LICENSE-THEMES').read(), b'LICENSE-THEMES')
            self.assertEqual(archive.extractfile(name + '/LICENSE-FONTS').read(), b'LICENSE-FONTS')
            self.assertEqual(archive.extractfile(name + '/LICENSE-BUN').read(), b'LICENSE-BUN')
            for desktop in ['lenz.desktop', 'lenz-diff.desktop', 'lenz-sql.desktop']:
                self.assertEqual(archive.extractfile(f'{name}/{desktop}').read(), f'packaging/{desktop}'.encode())
            for icon in ICONS:
                self.assertEqual(archive.extractfile(f'{name}/{Path(icon).name}').read(), icon.encode())
        calls = json.loads((self.root / 'calls.json').read_text())
        self.assertEqual([args[args.index('-p') + 1] for args in calls],
                         ['lenz-launcher', 'code-gui', 'code-tui', 'lenz', 'lenz-tui', 'sql-gui', 'sql-tui'], 'built separately')
        for args in calls:
            self.assertEqual(args[args.index('--target') + 1], 'x86_64-test-linux-gnu')

    def test_archives_hide_the_builder_and_binaries_with_their_home_are_refused(self):
        result = self.package()
        self.assertEqual(result.returncode, 0, result.stderr)
        with tarfile.open(self.root / 'target/package/lenz-0.2.0-x86_64-test-linux-gnu.tar.gz') as archive:
            self.assertTrue(all(m.uid == 0 and m.gid == 0 for m in archive.getmembers()), 'files owned by root')
            self.assertFalse([n for n in archive.getnames() if '/._' in n])
        calls = json.loads((self.root / 'calls.json').read_text())
        self.assertTrue(calls, 'cargo ran')
        # a binary that still names the builder's home (an unmapped source path) is not packaged
        self.env['HOME'] = str(self.root / 'home')
        self.fake('cargo', (self.tools / 'cargo').read_text().split('\n', 1)[1].replace(
            "b'fresh ' + name.encode()", "('fresh ' + os.environ['HOME'] + '/src/lib.rs').encode()"))
        result = self.package()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('nothing packaged', result.stderr)
        self.assertIn(str(self.root / 'home/src/lib.rs'), result.stderr, 'the offending path is named')
        # both compilers were told to map the checkout and Cargo's home
        flags = json.loads((self.root / 'flags.json').read_text())
        self.assertIn(f'--remap-path-prefix={self.root.resolve()}=/lenz', flags['RUSTFLAGS'])
        self.assertIn('=/cargo', flags['RUSTFLAGS'])
        self.assertIn('--remap-path-prefix=/rustup/toolchain=/rustc', flags['RUSTFLAGS'])
        for var in ('CFLAGS', 'CXXFLAGS'):
            self.assertIn(f'-ffile-prefix-map={self.root.resolve()}=/lenz', flags[var])
        self.assertFalse((self.root / 'target/package/lenz-0.2.0-x86_64-test-linux-gnu.tar.gz').exists())

    def test_linux_package_has_no_app_bundle(self):
        result = self.package()
        self.assertEqual(result.returncode, 0, result.stderr)
        with tarfile.open(self.root / 'target/package/lenz-0.2.0-x86_64-test-linux-gnu.tar.gz') as archive:
            self.assertFalse([n for n in archive.getnames() if '.app/' in n])
            self.assertTrue(archive.getmember('lenz-0.2.0-x86_64-test-linux-gnu/lenz').isfile())

    def test_macos_package_bundles_each_app_with_its_icon(self):
        # The Dock shows a bare executable's generic icon at launch and quit; a bundle carries the logo.
        self.fake_rustc('aarch64-apple-darwin')
        self.fake('codesign', "import os, pathlib, sys; pathlib.Path(os.environ['LENZ_TEST_CALLS']).with_name('codesign.txt').open('a').write(' '.join(sys.argv[1:]) + chr(10))")
        self.artifact = self.root / 'custom target/aarch64-apple-darwin/dist/lenz'
        self.env['LENZ_TEST_ARTIFACT'] = str(self.artifact)
        result = self.package('0.2.0')
        self.assertEqual(result.returncode, 0, result.stderr)
        name = 'lenz-0.2.0-aarch64-apple-darwin'
        with tarfile.open(self.root / 'target/package' / (name + '.tar.gz')) as archive:
            import plistlib
            built = dict(SHIPPED)
            for bundle, (main, icon, executables) in BUNDLES.items():
                app = f'{name}/{bundle}.app/Contents/'
                self.assertEqual(sorted(n.removeprefix(app + 'MacOS/') for n in archive.getnames() if n.startswith(app + 'MacOS/')),
                                 sorted(executables))
                for installed in executables:
                    self.assertEqual(archive.extractfile(app + 'MacOS/' + installed).read(), b'fresh ' + built[installed].encode())
                    self.assertTrue(archive.getmember(app + 'MacOS/' + installed).mode & 0o111, 'executable')
                    link = archive.getmember(f'{name}/{installed}')
                    self.assertTrue(link.issym(), f'the top-level {installed} runs through its bundle')
                    self.assertEqual(link.linkname, f'{bundle}.app/Contents/MacOS/{installed}')
                self.assertEqual(archive.extractfile(app + f'Resources/{icon}.icns').read(), f'assets/{icon}.icns'.encode())
                info = plistlib.loads(archive.extractfile(app + 'Info.plist').read())
                self.assertEqual((info['CFBundleExecutable'], info['CFBundleIconFile'], info['CFBundlePackageType']), (main, icon, 'APPL'))
                self.assertEqual((info['CFBundleName'], info['CFBundleShortVersionString']), (bundle, '0.2.0'))
                self.assertEqual(info['CFBundleIdentifier'], 'io.github.aantoniadis.' + bundle.lower().replace(' ', '.'))
            self.assertEqual(sorted(sum((executables for *_, executables in BUNDLES.values()), [])), sorted(built), 'each once')
            self.assertEqual(archive.extractfile(name + '/LICENSE-THEMES').read(), b'LICENSE-THEMES')
            self.assertEqual(archive.extractfile(name + '/LICENSE-FONTS').read(), b'LICENSE-FONTS')
            self.assertEqual(archive.extractfile(name + '/LICENSE-BUN').read(), b'LICENSE-BUN')
        signed = (self.root / 'codesign.txt').read_text().splitlines()
        self.assertEqual([line.rsplit('/', 1)[1] for line in signed], ['Lenz.app', 'Lenz Diff.app', 'Lenz SQL.app'])
        self.assertTrue(all(line.startswith('--force --sign -') for line in signed), signed)

    def test_macos_builds_outside_the_home_folder_unless_told_where(self):
        # gpui's shader library records its build folder, and a home folder in it would be refused.
        def target_dir(host, chosen):
            self.fake_rustc(host)
            self.fake('codesign', 'pass')
            self.artifact = self.root / f'out/{host}/dist/lenz'
            self.env['LENZ_TEST_ARTIFACT'] = str(self.artifact)
            if chosen is None:
                self.env.pop('CARGO_TARGET_DIR', None)
            else:
                self.env['CARGO_TARGET_DIR'] = chosen
            result = self.package('0.2.0')
            self.assertEqual(result.returncode, 0, result.stderr)
            return json.loads((self.root / 'flags.json').read_text())['CARGO_TARGET_DIR']
        self.assertEqual(target_dir('aarch64-apple-darwin', None), str(self.dist))
        self.assertEqual(self.dist.lstat().st_mode & 0o777, 0o700)
        self.dist.chmod(0o755)  # the builder's own folder from an earlier run stays usable
        self.assertEqual(target_dir('aarch64-apple-darwin', None), str(self.dist))
        self.assertEqual(target_dir('aarch64-apple-darwin', '/elsewhere'), '/elsewhere')
        self.assertIsNone(target_dir('x86_64-test-linux-gnu', None))

    def test_macos_refuses_a_shared_build_folder_others_could_change(self):
        self.fake_rustc('aarch64-apple-darwin')
        self.env.pop('CARGO_TARGET_DIR')
        script = self.root / 'packaging/package.sh'
        def refused():
            (self.root / 'calls.json').unlink(missing_ok=True)
            result = self.package('0.2.0')
            self.assertNotEqual(result.returncode, 0)
            self.assertIn('must be your own folder', result.stderr)
            self.assertFalse((self.root / 'calls.json').exists(), 'no build ran')
        elsewhere = self.root / 'elsewhere'
        elsewhere.mkdir(mode=0o700)
        self.dist.symlink_to(elsewhere)
        refused()
        self.dist.unlink()
        for mode in (0o777, 0o770, 0o1777):
            self.dist.mkdir(exist_ok=True)
            self.dist.chmod(mode)
            refused()
        self.dist.rmdir()
        self.dist.write_text('a file')
        refused()
        if os.getuid() != 0:
            # Another account's folder: root's /usr stands in for it, and is only looked at.
            script.write_text(script.read_text().replace(str(self.dist), '/usr'))
            refused()

    def test_windows_package_is_a_zip_of_exe_files_without_the_builders_profile(self):
        self.fake_rustc('x86_64-pc-windows-msvc')
        # Git Bash's cygpath: /c/x -> C:\x
        self.fake('cygpath', "import sys; p = sys.argv[-1]; print(p[1].upper() + ':' + p[2:].replace('/', chr(92)) if p.startswith('/') and len(p) > 2 and p[2] == '/' else p.replace('/', chr(92)))")
        self.artifact = self.root / 'custom target/x86_64-pc-windows-msvc/dist/lenz'
        self.env['LENZ_TEST_ARTIFACT'] = str(self.artifact)
        self.env['USERPROFILE'] = '/c/Users/Builder'
        result = self.package('0.2.0')
        self.assertEqual(result.returncode, 0, result.stderr)
        name = 'lenz-0.2.0-x86_64-pc-windows-msvc'
        import zipfile
        with zipfile.ZipFile(self.root / 'target/package' / (name + '.zip')) as archive:
            names = archive.namelist()
            for installed, executable in SHIPPED:
                self.assertEqual(archive.read(f'{name}/{installed}.exe'), b'fresh ' + executable.encode())
            self.assertEqual(archive.read(name + '/LICENSE-THEMES'), b'LICENSE-THEMES')
            self.assertFalse([n for n in names if n.endswith(('.desktop', '.png'))], 'no Linux desktop files')
            self.assertEqual(names, sorted(names))
            self.assertTrue(all(i.date_time == (1980, 1, 1, 0, 0, 0) for i in archive.infolist()))
        digest = (self.root / 'target/package' / (name + '.zip.sha256')).read_text()
        self.assertTrue(digest.rstrip().endswith(name + '.zip'), digest)
        self.assertFalse((self.root / 'target/package' / (name + '.tar.gz')).exists())
        flags = json.loads((self.root / 'flags.json').read_text())
        self.assertIn('=/lenz', flags['RUSTFLAGS'])
        self.assertNotIn('-ffile-prefix-map', flags['CFLAGS'] or '', 'MSVC has no prefix map')
        # A binary naming the profile, in any case, is refused.
        self.fake('cargo', (self.tools / 'cargo').read_text().split('\n', 1)[1].replace(
            "b'fresh ' + name.encode()", "b'fresh C:\\\\USERS\\\\builder\\\\.cargo\\\\registry\\\\x.c'"))
        result = self.package('0.2.0')
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('nothing packaged', result.stderr)
        self.assertIn('outside the user profile', result.stderr)
        self.assertFalse((self.root / 'target/package' / (name + '.zip')).exists())

    def test_missing_artifact_does_not_package_stale_binary(self):
        self.env['LENZ_TEST_SKIP_ARTIFACT'] = '1'
        result = self.package()
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse((self.root / 'target/package/lenz-0.2.0-x86_64-test-linux-gnu.tar.gz').exists())

    def test_aur_installs_the_launcher_its_apps_desktop_entries_and_notices(self):
        archive = self.root / 'lenz-0.2.0-x86_64-unknown-linux-gnu'
        archive.mkdir()
        for name in [installed for installed, _ in SHIPPED] + ['lenz.desktop', 'lenz-diff.desktop', 'lenz-sql.desktop', 'lenz-code.png', 'lenz-diff.png', 'lenz-sql.png',
                                                             'README.md', 'LICENSE-MIT', 'LICENSE-APACHE', 'NOTICE',
                                                             'LICENSE-THEMES', 'LICENSE-FONTS', 'LICENSE-BUN']:
            (archive / name).write_text(name)
        recipe = Path(__file__).resolve().parents[1] / 'packaging/aur/PKGBUILD'
        installed = self.root / 'installed'
        result = subprocess.run(['bash', '-c', 'source "$1"; pkgver=0.2.0; CARCH=x86_64; pkgdir="$2"; package',
                                 'package-test', str(recipe), str(installed)],
                                cwd=self.root, env=self.env, capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        for name, _ in SHIPPED:
            path = installed / 'usr/bin' / name
            self.assertEqual(path.read_text(), name)
            self.assertTrue(path.stat().st_mode & 0o111, name)
        for desktop in ['lenz.desktop', 'lenz-diff.desktop', 'lenz-sql.desktop']:
            self.assertEqual((installed / 'usr/share/applications' / desktop).read_text(), desktop)
            entry = (Path(__file__).resolve().parents[1] / 'packaging' / desktop).read_text()
            icon = next(line for line in entry.splitlines() if line.startswith('Icon=')).removeprefix('Icon=') + '.png'
            self.assertEqual((installed / 'usr/share/pixmaps' / icon).read_text(), icon, 'the icon the entry names')
        self.assertEqual((installed / 'usr/share/licenses/lenz/LICENSE-THEMES').read_text(), 'LICENSE-THEMES')
        self.assertEqual((installed / 'usr/share/licenses/lenz/LICENSE-FONTS').read_text(), 'LICENSE-FONTS')
        self.assertEqual((installed / 'usr/share/licenses/lenz/LICENSE-BUN').read_text(), 'LICENSE-BUN')

    def test_rejects_version_path_before_build_or_removal(self):
        marker = self.root / 'target/keep'
        marker.mkdir()
        for version in ['../../keep', '/tmp/escape', '.', '..', '0.2.0/../../keep', '0.2.0 with space']:
            with self.subTest(version=version):
                self.assertNotEqual(self.package(version).returncode, 0)
                self.assertFalse((self.root / 'calls.json').exists())
                self.assertTrue(marker.is_dir())


if __name__ == '__main__':
    unittest.main()
