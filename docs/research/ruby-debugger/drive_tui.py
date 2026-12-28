"""Drive the real lenz-code-tui in a pseudo-terminal: debug a Rails app's request through breakpoints.

Usage: python3 -I drive_tui.py BINARY APP_DIR OUT_DIR PYLIB
Each step's screen is written to OUT_DIR; the run ends with a summary line.
"""
import fcntl, json, os, pty, select, struct, subprocess, sys, termios, threading, time, urllib.request

binary, app, out, pylib = sys.argv[1:5]
sys.path.insert(0, pylib)
import pyte  # noqa: E402

COLS, ROWS = 140, 45
os.makedirs(out, exist_ok=True)
home = os.path.join(out, "home")
os.makedirs(home, exist_ok=True)
env = dict(os.environ, HOME=home, XDG_CONFIG_HOME=f"{home}/config", XDG_STATE_HOME=f"{home}/state", XDG_CACHE_HOME=f"{home}/cache",
           XDG_DATA_HOME=f"{home}/data", TERM="xterm-256color", COLORTERM="truecolor")
# The folder is trusted, as the adapter tests do: no trust dialog for language servers.
os.makedirs(f"{home}/config/lenz-code", exist_ok=True)
with open(f"{home}/config/lenz-code/providers.json", "w") as f:
    json.dump({"trusted": [os.path.realpath(app)]}, f)

master, slave = pty.openpty()
fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))
proc = subprocess.Popen([binary, app], stdin=slave, stdout=slave, stderr=slave, env=env, cwd=app, start_new_session=True)
os.close(slave)
screen = pyte.Screen(COLS, ROWS)
stream = pyte.ByteStream(screen)
lock = threading.Lock()


def reader():
    while True:
        try:
            r, _, _ = select.select([master], [], [], 0.2)
            if r:
                data = os.read(master, 65536)
                if not data:
                    return
                with lock:
                    stream.feed(data)
        except OSError:
            return


threading.Thread(target=reader, daemon=True).start()
t0 = time.monotonic()
steps = []


def text():
    with lock:
        return "\n".join(screen.display)


def dump(name):
    with open(os.path.join(out, f"{len(steps):02d}-{name}.txt"), "w") as f:
        f.write(text())


def send(data, pause=0.3):
    os.write(master, data)
    time.sleep(pause)


def wait(name, predicate, timeout=60):
    start = time.monotonic()
    while time.monotonic() - start < timeout:
        if predicate(text()):
            took = time.monotonic() - start
            steps.append((name, True, round(took, 2)))
            dump(name)
            print(f"PASS {name} ({took:.2f}s)", flush=True)
            return True
        time.sleep(0.1)
    steps.append((name, False, timeout))
    dump(name + "-TIMEOUT")
    print(f"FAIL {name}: timed out; screen saved", flush=True)
    return False


def http(path, result):
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:3000{path}", timeout=120) as r:
            result.append(r.status)
    except Exception as e:  # noqa: BLE001
        result.append(repr(e))


KEYS = {
    "ctrl-p": b"\x10", "enter": b"\r", "esc": b"\x1b", "ctrl-g": b"\x07",
    "ctrl-f8": b"\x1b[19;5~", "alt-shift-f9": b"\x1b[20;4~", "f6": b"\x1b[17~", "f9": b"\x1b[20~",
    "ctrl-shift-f2": b"\x1b[1;6Q", "f10": b"\x1b[21~", "ctrl-q": b"\x11", "alt-f8": b"\x1b[19;3~",
}

ok = wait("project open", lambda s: "blog" in s, 30)
# Open the controller through Find File, then go to line 7 and set a breakpoint there.
send(KEYS["ctrl-p"])
send(b"posts_controller", 1.0)
send(KEYS["enter"], 1.5)
wait("controller open", lambda s: "class PostsController" in s, 20)
send(KEYS["ctrl-g"])
send(b"7")
send(KEYS["enter"], 1.0)
send(KEYS["ctrl-f8"], 1.0)
wait("breakpoint drawn on line 7", lambda s: any("●" in line and "greeting" in line for line in s.splitlines()), 10)
# Debug… → Rails server.
send(KEYS["alt-shift-f9"], 1.0)
wait("Debug chooser lists Rails server", lambda s: "Rails server" in s and "Debug" in s, 15)
send(b"Rails server")
send(KEYS["enter"], 1.0)
wait("debugger connected and running", lambda s: "Debug Rails server: running" in s or "Connected" in s, 60)
# Rails answers /up, then a request to /posts stops at the breakpoint.
deadline = time.monotonic() + 60
while time.monotonic() < deadline:
    up = []
    http("/up", up)
    if up and up[0] == 200:
        break
    time.sleep(0.3)
print(f"Rails /up: {up}", flush=True)
result = []
request = threading.Thread(target=http, args=("/posts", result), daemon=True)
request.start()
wait("stopped at the breakpoint with its variables", lambda s: "paused" in s and "count = 1 (Integer)" in s, 60)
wait("inline value after line 6", lambda s: "count = Post.count  count = 1" in s, 10)
wait("execution point drawn on line 7", lambda s: any("➤" in line and "greeting" in line for line in s.splitlines()), 10)
# Step Over: line 8.
send(KEYS["f6"], 0.5)
wait("step over reaches line 8", lambda s: "paused (step)" in s, 20)
# Evaluate an expression in the frame.
send(KEYS["alt-f8"], 0.5)
send(b"count + 41")
send(KEYS["enter"], 0.5)
wait("evaluation answered in the status bar", lambda s: "count + 41 = 42" in s, 20)
# Resume: the request completes.
send(KEYS["f9"], 0.5)
request.join(60)
print(f"/posts after Resume: {result}", flush=True)
steps.append(("request completes after Resume", result == [200], 0))
dump("after-resume")
# Stop the server through the debugger, then quit Lenz.
send(KEYS["ctrl-shift-f2"], 2.0)
wait("program ended", lambda s: "ended" in s, 20)
send(KEYS["ctrl-q"], 1.0)
try:
    proc.wait(10)
except subprocess.TimeoutExpired:
    send(KEYS["ctrl-q"], 1.0)
gone = proc.poll() is not None
steps.append(("lenz-code-tui quits", gone, 0))
if not gone:
    proc.kill()
subprocess.run(["pkill", "-f", "puma.*:3000"], check=False)
passed = sum(1 for s in steps if s[1])
print(f"{passed}/{len(steps)} steps passed in {time.monotonic() - t0:.1f}s", flush=True)
with open(os.path.join(out, "steps.json"), "w") as f:
    json.dump(steps, f, indent=1)
