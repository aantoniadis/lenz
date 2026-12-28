#!/bin/bash
# Drive the real lenz-code on a private Xvfb display: breakpoint, Debug… Rails server, a request stopping there, Step
# Over, Evaluate, Resume, Stop. Screenshots go to OUT; the request's result is printed.
# Usage: drive_gui.sh BINARY APP OUT
set -u
BIN=$1 APP=$2 OUT=$3
mkdir -p "$OUT/home/config/lenz-code"
HOME_DIR="$OUT/home"
printf '{"trusted": ["%s"]}\n' "$(realpath "$APP")" > "$HOME_DIR/config/lenz-code/providers.json"
export DISPLAY=:95 VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json
Xvfb :95 -screen 0 1600x1000x24 -nolisten tcp > /dev/null 2>&1 &
XVFB=$!
sleep 1
shot() { import -window root -display :95 "$OUT/$1.png"; echo "shot $1"; }
key() { xdotool key --clearmodifiers "$@"; sleep 0.6; }
( cd "$APP" && HOME="$HOME_DIR" XDG_CONFIG_HOME="$HOME_DIR/config" XDG_STATE_HOME="$HOME_DIR/state" XDG_CACHE_HOME="$HOME_DIR/cache" \
  XDG_DATA_HOME="$HOME_DIR/data" exec "$BIN" "$APP" ) > "$OUT/lenz.log" 2>&1 &
LENZ=$!
sleep 4; WIN=$(xdotool search --onlyvisible --name 'Lenz Code' 2>/dev/null | head -1)

echo "window $WIN"
xdotool windowfocus --sync "$WIN" 2>/dev/null; sleep 2
shot 01-open
key ctrl+p; xdotool type --delay 30 posts_controller; sleep 1; key Return; sleep 1.5
key ctrl+g; xdotool type 7; key Return
key ctrl+F8
shot 02-breakpoint
key alt+shift+F9; sleep 1; xdotool type --delay 30 'Rails server'; sleep 1
shot 03-debug-chooser
key Return
for i in $(seq 1 120); do curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:3000/up 2>/dev/null | grep -q 200 && break; sleep 0.5; done
echo "rails up after ${i} polls"
( curl -s -o /dev/null -w 'posts:%{http_code}\n' --max-time 120 http://127.0.0.1:3000/posts > "$OUT/posts.txt" ) &
CURL=$!
sleep 4
shot 04-stopped
key F6; sleep 2
shot 05-step-over
key alt+F8; sleep 1; xdotool type --delay 30 'count + 41'; sleep 1; key Return; sleep 2
shot 06-evaluated
key F9; wait $CURL; cat "$OUT/posts.txt"
key ctrl+shift+F2; sleep 3
shot 07-stopped-server
kill $LENZ 2>/dev/null; sleep 1; kill -9 $LENZ 2>/dev/null
pkill -f 'puma.*:3000' 2>/dev/null
kill $XVFB
echo done
