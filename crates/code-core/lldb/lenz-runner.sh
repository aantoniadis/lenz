# What Cargo starts in place of the program that Lenz debugs: it says which program was built, waits for the debugger, and
# becomes the program.
whole=$LENZ_RUNNER_WHOLE
unset LENZ_RUNNER_NAMES LENZ_RUNNER_WHOLE ${LENZ_RUNNER_NAMES}
d=${0%/*}
# Only the first program of a run is debugged, and none begins after Stop.
mkdir "$d/first" 2>/dev/null || { [ -e "$d/stopped" ] && exit 1; exec "$@"; }
case $1 in /*) p=$1;; *) p=$PWD/$1;; esac
shift
# GDB starts the program itself: it is told all of it, and this script stays in its place until Lenz says how it ended.
if [ "$whole" ]; then
    : > "$d/args"
    [ $# -eq 0 ] || printf '%s\0' "$@" > "$d/args"
    env -0 > "$d/env" && tty > "$d/tty" || exit 1
fi
# Written aside first: Lenz sees all of it or nothing.
mkfifo -m 600 "$d/go" && printf '%s' "$p" > "$d/new" && mv "$d/new" "$d/program" || exit 1
# Lenz answers with `set -- <launcher> "$p" "$@"`, or with `exit <code>`. The shell of macOS reads no pipe with `.`.
answer=$(cat "$d/go") && [ "$answer" ] || exit 1
# A signal ended the program under GDB.
[ -s "$d/signal" ] && exit "$(cat "$d/signal")"
eval "$answer"
# For another terminal LLDB's launcher clears the tab, and with it what Cargo said.
case $TERM in xterm*) export TERM=screen-256color;; esac
exec "$@"
