"""Lenz's Recording probe helper for Python.

A Recording's driver puts this file's folder on sys.path (its path is in LENZ_PROBE_HELPER), imports it and runs the
call it observes in `with lenz_probe.record(): ...`. While the block runs, a trace function (sys.settrace, so every
Python 3 has it) writes each watched step's value as one JSON line to the file in LENZ_PROBE_FILE. A value is read just
after its line ran: when its frame reaches its next line or returns. A parameter on a `def` line is read as the
function is called, and a line that runs again in a loop is another hit. The steps come from the JSON file in
LENZ_PROBE_STEPS: [{"file": absolute path, "line": from 1, "name": "count"}]. A name is a variable, or a dotted path
to an attribute an object holds itself (`self.total`; properties are never called). Lenz removes this file with the
rest of the Recording's private folder.
"""
import contextlib
import json
import os
import re
import sys
import threading

MAX_HITS = 5000
MAX_TEXT = 500
_NAME = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_][A-Za-z0-9_]*)*$")


def _real(path):
    try:
        return os.path.realpath(path)
    except (OSError, ValueError):
        return path


# By file (as given and as its real path, so a symlinked folder matches), then by line: the names to read.
_steps = {}
with open(os.environ["LENZ_PROBE_STEPS"], encoding="utf-8") as _f:
    for _s in json.load(_f):
        _name, _line = _s.get("name"), _s.get("line")
        if not isinstance(_name, str) or not _NAME.match(_name) or not isinstance(_line, int):
            continue
        _path = os.path.abspath(str(_s.get("file", "")))
        for _p in {_path, _real(_path)}:
            _steps.setdefault(_p, {}).setdefault(_line, []).append(_name)
_files = {}
_out = open(os.environ["LENZ_PROBE_FILE"], "a", encoding="utf-8")
_hits = {}
_written = [0]
_lock = threading.Lock()
_MISSING = object()


def _lines(filename):
    """The watched lines of the code object's file, or None."""
    try:
        return _files[filename]
    except KeyError:
        found = _steps.get(filename) or _steps.get(os.path.abspath(filename)) or _steps.get(_real(filename))
        _files[filename] = found
        return found


def _read(frame, name):
    """The value `name` has in `frame`, or _MISSING."""
    first, *rest = name.split(".")
    scope = frame.f_locals
    value = scope[first] if first in scope else frame.f_globals.get(first, _MISSING)
    for part in rest:
        if value is _MISSING:
            break
        held = getattr(value, "__dict__", None)
        value = held[part] if isinstance(held, dict) and part in held else _MISSING
    return value


def _text(value):
    try:
        shown = repr(value)
    except Exception as e:  # noqa: BLE001 — a broken __repr__ must not stop the run
        shown = "<%s in repr>" % type(e).__name__
    return shown if len(shown) <= MAX_TEXT else shown[:MAX_TEXT] + "…"


def _write(filename, line, names, frame):
    for name in names:
        try:
            value = _read(frame, name)
        except Exception:  # noqa: BLE001
            continue
        if value is _MISSING:
            continue
        with _lock:
            key = (filename, line, name)
            _hits[key] = _hits.get(key, 0) + 1
            _written[0] += 1
            if _written[0] > MAX_HITS:
                continue
            record = {"anchor": "%s:%d" % (filename, line), "name": name, "value": _text(value), "hit": _hits[key]}
            _out.write(json.dumps(record) + "\n")
            _out.flush()


def _call(frame, event, arg):
    """Traces a new frame when its file holds watched lines."""
    if event != "call":
        return None
    filename = frame.f_code.co_filename
    lines = _lines(filename)
    if lines is None:
        return None
    names = lines.get(frame.f_lineno)
    if names:
        _write(filename, frame.f_lineno, names, frame)
    pending = []

    def local(frame, event, arg):
        if pending and event in ("line", "return"):
            _write(filename, pending[0], pending[1], frame)
            pending.clear()
        if event == "line":
            names = lines.get(frame.f_lineno)
            if names:
                pending.extend((frame.f_lineno, names))
        return local

    return local


@contextlib.contextmanager
def record():
    """Runs the `with` block with the probes on."""
    before = sys.gettrace()
    threading.settrace(_call)
    sys.settrace(_call)
    try:
        yield
    finally:
        sys.settrace(before)
        threading.settrace(before)
        _out.flush()
