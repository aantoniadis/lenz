"""Lenz's Recording probe helper for Rust, on Linux with gdb and Python 3.8 or later.

Lenz runs it as `python3 lenz_probe_gdb.py <module file> <driver>` in a throwaway worktree of the project, where the
module file ends with `#[cfg(test)] #[path = "<driver>"] mod lenz_recording;`. It builds the module's package's test
harnesses with cargo in a `lenz-recording` profile (full debug info, no optimisation) in the project's own target
folder, then runs each under gdb (rust-gdb when installed, for Rust's pretty-printers) with this same file as gdb's
script. Inside gdb it records the steps listed in LENZ_PROBE_STEPS (tab-separated: path, line, name) while the
driver's `lenz_recording::record` test is on the stack: a breakpoint at each step, stepped over with `next` and read in
the same frame once it is on another line, or as it was before the line when the frame returned. A function's own
line stops after its prologue, where its parameters are read. A name is a variable or a dotted path of fields
(`self.total`), shown as gdb prints it. Values are written as JSON lines to LENZ_PROBE_FILE; a line that runs again is
another hit. The build's time goes to LENZ_PROBE_WORK/build-seconds.

Sharing the project's target folder is safe: the profile keeps its output apart from the project's own builds, and
the worktree's files are newer than any earlier Recording's output, so cargo rebuilds the project's crates (not its
dependencies) rather than reusing a build of other sources.
"""
import json
import os
import re
import shutil
import subprocess
import sys
import time

MAX_TEXT = 500
MAX_HITS = 5000
NAME = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*(\.[A-Za-z_][A-Za-z0-9_]*)*$")
PROFILE = "lenz-recording"
# Option and Result as gdb names them: `core::option::Option<&str>::Some("5")` shows as `Some("5")`.
STD_ENUM = re.compile(r"\b(?:core|std)::(?:option::Option|result::Result)<.*?>::(Some|None|Ok|Err)\b")


def read_steps(path):
    """{(absolute file, line): [names]} from the tab-separated steps file."""
    places = {}
    with open(path, encoding="utf-8") as f:
        for row in f:
            parts = row.rstrip("\n").split("\t")
            if len(parts) != 3 or not NAME.match(parts[2]):
                continue
            try:
                line = int(parts[1])
            except ValueError:
                continue
            places.setdefault((os.path.realpath(parts[0]), line), []).append(parts[2])
    return places


# ---- Outside gdb: build, then run each test harness under gdb ---------------------------------------------------

def say(text):
    print("lenz: " + text, file=sys.stderr, flush=True)


def metadata(cwd):
    out = subprocess.run(["cargo", "metadata", "--no-deps", "--format-version", "1"], cwd=cwd, capture_output=True, text=True)
    if out.returncode != 0:
        say("cargo metadata failed:\n" + out.stderr)
        sys.exit(out.returncode)
    return json.loads(out.stdout)


def target_dir(cwd):
    """The project's own target folder, so builds after the first are incremental: CARGO_TARGET_DIR, else where cargo
    puts the real project's (LENZ_PROJECT) target, not the throwaway worktree's."""
    if os.environ.get("CARGO_TARGET_DIR"):
        return os.environ["CARGO_TARGET_DIR"]
    project = os.environ.get("LENZ_PROJECT")
    return metadata(project if project and os.path.isdir(project) else cwd)["target_directory"]


def lock_file(cwd, meta):
    """The real project's Cargo.lock in the worktree when Git left it out (an ignored lock file), so the build uses
    the versions the project uses."""
    project = os.environ.get("LENZ_PROJECT")
    lock = os.path.join(meta["workspace_root"], "Cargo.lock")
    if not project or os.path.exists(lock):
        return
    source = os.path.join(project, os.path.relpath(meta["workspace_root"], cwd), "Cargo.lock")
    if os.path.isfile(source):
        shutil.copyfile(source, lock)


def main(module, driver):
    cwd = os.getcwd()
    work = os.environ["LENZ_PROBE_WORK"]
    os.makedirs(work, exist_ok=True)
    meta = metadata(cwd)
    lock_file(cwd, meta)
    module_path = os.path.realpath(os.path.join(cwd, module))
    package = None
    for p in meta["packages"]:
        root = os.path.realpath(os.path.dirname(p["manifest_path"]))
        if module_path.startswith(root + os.sep) and (package is None or len(root) > len(os.path.dirname(package["manifest_path"]))):
            package = p
    if package is None:
        say(module + " is in no package of this workspace")
        return 2
    kinds = {k for t in package["targets"] for k in t["kind"]}
    targets = (["--lib"] if "lib" in kinds else []) + (["--bins"] if "bin" in kinds else [])
    command = ["cargo", "test", "--no-run", "--message-format=json-render-diagnostics", "-p", package["name"], *targets,
               "--profile", PROFILE, "--config", 'profile.%s.inherits="dev"' % PROFILE, "--config", "profile.%s.debug=2" % PROFILE,
               "--config", "profile.%s.opt-level=0" % PROFILE, "--config", 'profile.%s.strip="none"' % PROFILE]
    env = dict(os.environ, CARGO_TARGET_DIR=target_dir(cwd))
    say(" ".join(command) + " (in " + env["CARGO_TARGET_DIR"] + ")")
    started = time.monotonic()
    build = subprocess.Popen(command, cwd=cwd, env=env, stdout=subprocess.PIPE, text=True)
    executables = []
    for line in build.stdout:
        try:
            message = json.loads(line)
        except ValueError:
            continue
        if message.get("reason") == "compiler-artifact" and message.get("executable") and message.get("profile", {}).get("test") \
                and message.get("package_id") == package["id"]:
            executables.append(message["executable"])
    code = build.wait()
    seconds = time.monotonic() - started
    with open(os.path.join(work, "build-seconds"), "w") as f:
        f.write("%.1f" % seconds)
    say("built in %.1fs" % seconds)
    if code != 0:
        say("the build failed (exit %d)" % code)
        return code
    gdb = shutil.which("rust-gdb") or shutil.which("gdb")
    if gdb is None:
        say("gdb is not installed: Lenz reads Rust values through gdb")
        return 2
    result = 0
    for exe in executables:
        run = subprocess.run([gdb, "-q", "-batch", "-nx", "-x", os.path.abspath(__file__), "--args", exe, "lenz_recording::record",
                              "--nocapture", "--test-threads=1"], cwd=cwd)
        result = result or run.returncode
    return result


# ---- Inside gdb ---------------------------------------------------------------------------------------------------

def in_gdb():
    import gdb  # noqa: F401  (only inside gdb)

    places = read_steps(os.environ["LENZ_PROBE_STEPS"])
    out = open(os.environ["LENZ_PROBE_FILE"], "a", encoding="utf-8")
    hits = {}
    written = [0]
    state = {"stops": [], "exit": None}

    for setting in ["suppress-cli-notifications on", "print thread-events off", "print inferior-events off", "pagination off", "confirm off", "breakpoint pending on", "print pretty off", "startup-with-shell off",
                    "scheduler-locking step", "print elements 20", "print repeats unlimited"]:
        try:
            gdb.execute("set " + setting, to_string=True)
        except gdb.error:
            pass
    by_number = {}
    for (file, line), names in places.items():
        try:
            bp = gdb.Breakpoint("%s:%d" % (file, line), internal=True)
        except gdb.error:
            continue
        by_number[bp.number] = (file, line, names)

    def stopped(event):
        state["stops"] = [b.number for b in getattr(event, "breakpoints", []) if b.number in by_number]

    def exited(event):
        state["exit"] = getattr(event, "exit_code", 0)

    gdb.events.stop.connect(stopped)
    gdb.events.exited.connect(exited)

    def depth(frame):
        n = 0
        while frame is not None:
            n += 1
            frame = frame.older()
        return n

    def recording(frame):
        while frame is not None:
            name = frame.name() or ""
            if "lenz_recording::record" in name:
                return True
            frame = frame.older()
        return False

    pointers = (gdb.TYPE_CODE_PTR, gdb.TYPE_CODE_REF, getattr(gdb, "TYPE_CODE_RVALUE_REF", gdb.TYPE_CODE_REF))

    def shown(value):
        """The value as gdb prints it, through references and pointers (a &HashMap shows the map)."""
        for _ in range(3):
            if value.type.strip_typedefs().code not in pointers or int(value) == 0:
                break
            value = value.dereference()
        return str(value)

    def read(names):
        values = {}
        for name in names:
            try:
                text = shown(gdb.parse_and_eval(name))
            except (gdb.error, RuntimeError):
                continue
            if "<optimized out>" in text:
                continue
            text = STD_ENUM.sub(r"\1", text)
            values[name] = text if len(text) <= MAX_TEXT else text[:MAX_TEXT] + "…"
        return values

    def write(file, line, values):
        for name, value in values.items():
            key = (file, line, name)
            hits[key] = hits.get(key, 0) + 1
            written[0] += 1
            if written[0] > MAX_HITS:
                continue
            out.write(json.dumps({"anchor": "%s:%d" % (file, line), "name": name, "value": value, "hit": hits[key]}) + "\n")
        out.flush()

    pending = []  # (file, line, names, thread, depth, frame, before)
    command = "run"
    while True:
        state["stops"] = []
        try:
            gdb.execute(command, to_string=True)
        except gdb.error:
            break
        if state["exit"] is not None or not gdb.selected_inferior().pid:
            break
        try:
            frame = gdb.selected_frame()
        except gdb.error:
            break
        thread = gdb.selected_thread().num
        sal = frame.find_sal()
        here = sal.line
        d = depth(frame)
        for p in list(pending):
            file, line, names, p_thread, p_depth, p_frame, before = p
            if p_thread != thread:
                continue
            if d < p_depth or not p_frame.is_valid():
                # The frame returned: the line left its names as they were before it.
                pending.remove(p)
                write(file, line, before)
            elif d == p_depth and frame == p_frame and here != line:
                pending.remove(p)
                values = dict(before)
                values.update(read(names))
                write(file, line, values)
        for number in state["stops"]:
            file, line, names = by_number[number]
            if not recording(frame):
                continue
            if any(p[0] == file and p[1] == line and p[3] == thread and p[4] < d and p[5].function() != frame.function() for p in pending):
                continue  # a closure on the line being stepped over: the line's own frame reads it
            if here != line:
                write(file, line, read(names))  # a function's own line: stopped after its prologue
            else:
                pending.append((file, line, names, thread, d, frame, read(names)))
        command = "next" if any(p[3] == thread for p in pending) else "continue"
    out.close()
    gdb.execute("quit %d" % (state["exit"] or 0))


if __name__ == "__main__":
    try:
        import gdb  # noqa: F401
    except ImportError:
        if len(sys.argv) != 3:
            print("usage: lenz_probe_gdb.py <module file> <driver.rs>", file=sys.stderr)
            sys.exit(2)
        sys.exit(main(sys.argv[1], sys.argv[2]))
    in_gdb()
