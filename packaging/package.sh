#!/usr/bin/env bash
# Build a release tarball for this machine's target into target/package/ (nothing is uploaded):
#   packaging/package.sh 0.2.0
# Produces lenz-<version>-<target>.tar.gz (the lenz launcher and its six apps, README, licences) and its .sha256.
# On macOS the executables are inside Lenz.app, Lenz Diff.app and Lenz SQL.app, so the Dock shows each app's icon from
# launch to quit, with a top-level symlink for each. On Windows (Git Bash) it is a portable lenz-<version>-<target>.zip of the .exe files.
set -euo pipefail
cd "$(dirname "$0")/.."
version=${1:?usage: packaging/package.sh <version>}
if [[ ! $version =~ ^[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z][0-9A-Za-z.+-]*)?$ ]]; then
    echo 'version must be a numeric major.minor.patch with an optional prerelease/build suffix' >&2
    exit 1
fi
target=$(rustc -vV | sed -n 's/^host: //p')
test -n "$target"
windows=false
archive=tar.gz
if [[ $target == *-windows-* ]]; then windows=true archive=zip; fi
# Windows: `python` (a `python3` there may be the Microsoft Store's placeholder).
if $windows; then python=$(command -v python || command -v python3); else python=python3; fi
# A failed build must not leave an older archive looking like this one.
rm -f "target/package/lenz-$version-$target.$archive" "target/package/lenz-$version-$target.$archive.sha256"
# gpui compiles Metal shaders; the Command Line Tools have no `metal`, so fall back to an installed Xcode (as ci-local.sh).
if [[ $(uname) == Darwin && -z ${DEVELOPER_DIR:-} ]] && ! xcrun -find metal > /dev/null 2>&1 \
        && [[ -d /Applications/Xcode.app/Contents/Developer ]]; then
    export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
fi
# gpui's Metal shader library records the folder it was built in (Cargo's OUT_DIR), which no path map reaches: on
# macOS build outside the home folder (and its user name), unless told where.
if [[ $target == *-apple-darwin && -z ${CARGO_TARGET_DIR:-} ]]; then
    export CARGO_TARGET_DIR=/tmp/lenz-dist
    # /tmp is shared: another account must not own, link or be able to write the folder the apps are built in.
    mkdir -m 700 "$CARGO_TARGET_DIR" 2> /dev/null || true
    if ! python3 -c 'import os, stat, sys; s = os.lstat(sys.argv[1])
sys.exit(not (stat.S_ISDIR(s.st_mode) and s.st_uid == os.getuid() and not s.st_mode & 0o022))' "$CARGO_TARGET_DIR" 2> /dev/null; then
        echo "$CARGO_TARGET_DIR must be your own folder that no one else can change (not a link); remove it or set CARGO_TARGET_DIR" >&2
        exit 1
    fi
fi
# glibc before 2.38 has no strlcpy, which the PostgreSQL parser's C library expects (see packaging/glibc-strlcpy.h);
# only that library is built by make, so its flags reach it through make: cc-rs hands an exported CPPFLAGS to every
# crate's C and assembly.
# (macOS has no GNU_LIBC_VERSION: getconf fails there, which pipefail would make fatal)
glibc=$( (getconf GNU_LIBC_VERSION 2> /dev/null || true) | sed -n 's/^glibc 2\.\([0-9]*\).*/\1/p')
if [[ -n $glibc && $glibc -lt 38 ]]; then
    export MAKEFLAGS="${MAKEFLAGS:+$MAKEFLAGS }CPPFLAGS=-include\\ $PWD/packaging/glibc-strlcpy.h"
fi
artifact_json=$(mktemp)
trap 'rm -f "$artifact_json"' EXIT
# Packaging is host-only; Cargo's reported path also respects CARGO_TARGET_DIR. Each package builds on its own so
# the TUI does not pick up the GUI's features through Cargo feature unification.
# build <package> <executable>
build() {
    LENZ_BUILD_ID="$version ($(git rev-parse --short HEAD))" cargo build --profile dist --locked -p "$1" \
        --target "$target" --message-format=json-render-diagnostics > "$artifact_json"
    "$python" - "$artifact_json" "$2" <<'PY'
import json
from pathlib import Path
import sys

name = sys.argv[2]
records = [json.loads(line) for line in Path(sys.argv[1]).read_text().splitlines() if line.strip()]
executables = {record['executable'] for record in records
               if record.get('reason') == 'compiler-artifact'
               and record.get('target', {}).get('name') == name
               and 'bin' in record.get('target', {}).get('kind', [])
               and record.get('executable')}
if len(executables) != 1:
    sys.exit(f'Cargo did not report exactly one {name} executable; nothing packaged')
binary = Path(executables.pop()).resolve()
if not binary.is_file():
    sys.exit(f'Cargo reported a missing {name} executable; nothing packaged')
print(binary)
PY
}
# Source paths end up in the binaries: Rust's panic locations, and C's __FILE__ in the assert messages of
# tree-sitter and its grammars. Map the checkout and Cargo's home to fixed prefixes in both compilers, so no
# builder's home directory (and user name) ships. Both flag variables split on whitespace.
# With rustup's rust-src installed, rustc maps std's /rustc/<hash> paths back to the local toolchain; map that too.
# Windows compilers see C:\... paths, not Git Bash's /c/...: map those.
native() { if command -v cygpath > /dev/null; then cygpath -w "$1"; else printf '%s\n' "$1"; fi; }
if $windows; then
    checkout=$(native "$(pwd -P)")
    cargo_home=$(native "${CARGO_HOME:-$HOME/.cargo}")
else
    checkout=$(pwd -P)
    cargo_home=${CARGO_HOME:-$HOME/.cargo}
fi
sysroot=$(rustc --print sysroot)
case "$checkout$cargo_home$sysroot" in *[[:space:]]*) echo "build paths must not contain whitespace: $checkout, $cargo_home, $sysroot" >&2; exit 1;; esac
export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }--remap-path-prefix=$checkout=/lenz --remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$sysroot=/rustc"
# RUSTFLAGS replaces .cargo/config.toml's target flags, so the static C runtime is asked for again here: Windows
# without the Visual C++ Redistributable cannot load VCRUNTIME140.dll.
if $windows; then export RUSTFLAGS="$RUSTFLAGS -C target-feature=+crt-static"; fi
# MSVC's cl has no prefix map, so a Windows build's C sources (Cargo's registry) must lie outside the user profile:
# the profile check below refuses the build otherwise; set CARGO_HOME to a folder outside it.
if ! $windows; then
    cmap="-ffile-prefix-map=$checkout=/lenz -ffile-prefix-map=$cargo_home=/cargo"
    export CFLAGS="${CFLAGS:+$CFLAGS }$cmap" CXXFLAGS="${CXXFLAGS:+$CXXFLAGS }$cmap"
fi
# The installed name of each executable, and the package and Cargo executable it comes from.
names=(lenz lenz-code lenz-code-tui lenz-diff lenz-diff-tui lenz-sql lenz-sql-tui)
packages=(lenz-launcher code-gui code-tui lenz lenz-tui sql-gui sql-tui)
executables=(lenz-launcher lenz-code lenz-code-tui lenz lenz-tui lenz-sql lenz-sql-tui)
built=()
for i in "${!names[@]}"; do
    built+=("$(build "${packages[$i]}" "${executables[$i]}")")
done
if $windows; then
    # Windows paths ignore case, so a C:\Users\Name\ in any case is the profile.
    profile=$(native "${USERPROFILE:-$HOME}")\\
    for binary in "${built[@]}"; do
        if grep -qaiF "$profile" "$binary"; then
            echo "$binary still contains $profile; nothing packaged:" >&2
            echo "(a Windows build needs CARGO_HOME and the checkout outside the user profile)" >&2
            { strings -n 8 "$binary" 2>/dev/null || tr -c '[:print:]' '\n' < "$binary"; } | grep -aiF "$profile" | sort | uniq -c | sort -rn | head -10 >&2 || true
            exit 1
        fi
    done
fi
for binary in "${built[@]}"; do
    if grep -qaF "$HOME/" "$binary"; then
        echo "$binary still contains $HOME/; nothing packaged:" >&2
        strings -n 8 "$binary" 2>/dev/null | sed -n "s|.*\($HOME/[^\"' ]*\).*|\1|p" | sort | uniq -c | sort -rn | head -10 >&2 || true
        exit 1
    fi
done
name="lenz-$version-$target"
out=target/package
rm -rf "$out/$name"
mkdir -p "$out/$name"
if [[ $target == *-apple-darwin ]]; then
    # bundle <app> <identifier> <main executable> <icon>, with every executable bundle_of puts in it
    bundle() {
        local app="$out/$name/$1.app/Contents" i
        mkdir -p "$app/MacOS" "$app/Resources"
        for i in "${!names[@]}"; do
            if [[ $(bundle_of "${names[$i]}") == "$1" ]]; then
                cp "${built[$i]}" "$app/MacOS/${names[$i]}"
                ln -s "$1.app/Contents/MacOS/${names[$i]}" "$out/$name/${names[$i]}"
            fi
        done
        cp "assets/$4.icns" "$app/Resources/$4.icns"
        cat > "$app/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key><string>$3</string>
    <key>CFBundleIconFile</key><string>$4</string>
    <key>CFBundleIdentifier</key><string>$2</string>
    <key>CFBundleName</key><string>$1</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
        # The linker's ad-hoc signature covers the bare executable, not the bundle around it; sign the bundle.
        codesign --force --sign - "$out/$name/$1.app"
    }
    # The Dock shows the icon of the bundle an executable is in, so each windowed app has its own; the launcher and the
    # terminal apps are in Lenz Code's.
    bundle_of() {
        case $1 in lenz-diff) echo 'Lenz Diff' ;; lenz-sql) echo 'Lenz SQL' ;; *) echo Lenz ;; esac
    }
    bundle Lenz io.github.aantoniadis.lenz lenz lenz-code
    bundle 'Lenz Diff' io.github.aantoniadis.lenz.diff lenz-diff lenz-diff
    bundle 'Lenz SQL' io.github.aantoniadis.lenz.sql lenz-sql lenz-sql
elif $windows; then
    for i in "${!names[@]}"; do
        cp "${built[$i]}" "$out/$name/${names[$i]}.exe"
    done
else
    for i in "${!names[@]}"; do
        cp "${built[$i]}" "$out/$name/${names[$i]}"
    done
fi
cp README.md LICENSE-MIT LICENSE-THEMES LICENSE-FONTS LICENSE-BUN "$out/$name/"
cp crates/engine/LICENSE "$out/$name/LICENSE-APACHE"
cp crates/engine/NOTICE "$out/$name/NOTICE"
if ! $windows; then cp packaging/lenz.desktop packaging/lenz-diff.desktop packaging/lenz-sql.desktop assets/lenz-{code,diff,sql}.png "$out/$name/"; fi
if $windows; then
    # Sorted names and a fixed time: the zip records nothing about the builder or the build's moment.
    "$python" - "$out" "$name" <<'PY'
from pathlib import Path
import sys
import zipfile

out, name = Path(sys.argv[1]), sys.argv[2]
with zipfile.ZipFile(out / f'{name}.zip', 'w', zipfile.ZIP_DEFLATED) as archive:
    for path in sorted((out / name).rglob('*')):
        if path.is_file():
            info = zipfile.ZipInfo(path.relative_to(out).as_posix(), date_time=(1980, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = 0o644 << 16
            archive.writestr(info, path.read_bytes())
PY
# Files owned by root, without the builder's user or (on macOS) extended attributes and ._ files.
elif tar --version 2>/dev/null | grep -q bsdtar; then
    COPYFILE_DISABLE=1 tar --uid 0 --gid 0 --uname root --gname wheel --no-xattrs --no-mac-metadata \
        -C "$out" -czf "$out/$name.tar.gz" "$name"
else
    tar --owner=0 --group=0 --numeric-owner -C "$out" -czf "$out/$name.tar.gz" "$name"
fi
# macOS ships shasum; sha256sum only on recent releases.
(cd "$out" && if command -v sha256sum >/dev/null; then sha256sum "$name.$archive"; else shasum -a 256 "$name.$archive"; fi > "$name.$archive.sha256")
echo "$out/$name.$archive"
cat "$out/$name.$archive.sha256"
