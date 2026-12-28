#!/bin/sh
# Builds lenz-bun-debug.js from lenz-bun-debug.ts and Bun's debug adapter with bun-adapter.patch, the same bytes each time with
# the same Bun.
# Usage: build.sh <a checkout of https://github.com/oven-sh/bun at the commit below, with `bun install` run in
# packages/bun-debug-adapter-protocol>
# Fetches nothing. Without --production the bundle writes to stdout, where Lenz reads messages.
set -eu
commit=f4d77acea0cafb126149762d7b155707ac7d99ec
packages=$(cd "$1/packages" && pwd)
[ "$(git -C "$packages" rev-parse HEAD)" = "$commit" ] || { echo "$1 is not at Bun's commit $commit" >&2; exit 1; }
cd "$(dirname "$0")"; here=$(pwd)
work=$(mktemp -d); trap 'rm -r "$work"' EXIT
cp lenz-bun-debug.ts "$work"
cp -r "$packages/bun-debug-adapter-protocol" "$work"
ln -s "$packages/bun-inspector-protocol" "$work"
patch -s -p1 -d "$work" < bun-adapter.patch
cd "$work"
bun build lenz-bun-debug.ts --target=bun --production --outfile=out.js < /dev/null
note="Bun's debug adapter (https://github.com/oven-sh/bun, commit $commit; MIT) as bun-adapter.patch changes it, with source-map-js 1.0.2 (BSD-3-Clause): see LICENSE-BUN. Built by build.sh from lenz-bun-debug.ts and that, SHA-256 of both $(cat "$here/lenz-bun-debug.ts" "$here/bun-adapter.patch" | sha256sum | cut -c1-64)"
# Its first line, "// @bun", stays first: Bun runs such a file as it is.
sed "1a // $note" out.js > "$here/lenz-bun-debug.js"
