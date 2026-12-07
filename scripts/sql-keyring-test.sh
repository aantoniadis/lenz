#!/usr/bin/env bash
# Lenz SQL's OS keyring test against a private Secret Service: its own session bus, and a gnome-keyring-daemon whose
# keyring files live in a temporary home, unlocked with a throwaway password. The user's own keyring is never reached.
set -euo pipefail
cd "$(dirname "$0")/.."
binary=$(cargo test -p sql-core --lib --locked --no-run --message-format=json 2>/dev/null \
    | python3 -c 'import json,sys; print([m["executable"] for m in map(json.loads, sys.stdin) if m.get("profile",{}).get("test") and m.get("executable")][-1])')
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
HOME=$home XDG_DATA_HOME=$home/data XDG_RUNTIME_DIR=$home dbus-run-session -- bash -euo pipefail -c '
    printf "lenz-test" | gnome-keyring-daemon --unlock --components=secrets > /dev/null
    LENZ_PRIVATE_KEYRING=1 "$1" --exact secrets::tests::keyring_passwords_round_trip_on_a_private_bus --nocapture' _ "$binary"
