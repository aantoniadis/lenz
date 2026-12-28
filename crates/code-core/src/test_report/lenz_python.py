"""What Lenz's parts of Python's test runs share: the report, the project's own code, and two values as texts.

Each part follows this text in one file. It writes a line of JSON for each test that begins and each that ends to the file
LENZ_TEST_REPORT names, as Lenz's Ruby reporter does (`test_report.rs` reads them). It never changes what the run prints or
how it ends (but see `load` in unittest's part): an error of its own is kept to itself, and a report that cannot be written is
given up. Python 3.8.
"""

import io
import json
import os
import pprint
import re
import sys
import traceback
from contextlib import suppress

# A longer value is not kept: nobody reads it, and it would wait for its text.
LIMIT = 1 << 20
MESSAGE = 64 << 10
FRAMES = 50
COLOURS = re.compile(r"\x1b\[[0-9;]*m")
# From the one a test keeps when its phases differ to the one that says the most.
WORST = ["passed", "skipped", "pending", "failed", "error"]


class Report:
    def __init__(self, path, framework):
        self.out = open(path, "ab")
        self.examples = self.failures = 0
        self.write("start", framework=framework)

    def write(self, event, **more):
        if self.out is None:
            return
        try:
            self.out.write(json.dumps(dict(more, event=event), ensure_ascii=False).encode("utf-8", "replace") + b"\n")
            self.out.flush()
        except Exception:
            self.out = None

    def example(self, **test):
        self.examples += 1
        self.failures += test["status"] in ("failed", "error")
        self.write("example", **test)

    def finish(self):
        self.write("finish", examples=self.examples, failures=self.failures)

    def close(self):
        with suppress(Exception):
            self.out.close()
        self.out = None


class Project:
    def __init__(self, root, folder):
        self.root, self.folder = root, folder
        self.inside = (root + os.sep, folder + os.sep)
        # A Python kept inside the project is not the project's own code.
        self.python = tuple(p + os.sep for p in (sys.prefix, sys.base_prefix) if p.startswith(self.inside))

    def frames(self, stack):
        """The project's own of a traceback's frames, the innermost first."""
        return self.own((frame.f_code.co_filename, line, frame.f_code.co_name) for frame, line in reversed(stack))

    def own(self, places):
        """The project's own of these files with a line and a name."""
        found = []
        for file, line, label in places:
            inside = file.startswith(self.inside) and not (self.python and file.startswith(self.python))
            if inside and "site-packages" not in file.split(os.sep) and len(found) < FRAMES:
                found.append({"file": os.path.relpath(file, self.folder), "line": line, "label": label})
        return found


def add(test, status, message=None, backtrace=None, compared=None):
    """Adds to `test` what was said of it: the worst status counts, and every message. Of the rest the first stays."""
    if "status" not in test or WORST.index(status) > WORST.index(test["status"]):
        test["status"] = status
    if message:
        test["message"] = "\n".join(filter(None, [test.get("message"), message]))[:MESSAGE]
    if backtrace is not None:
        test.setdefault("backtrace", backtrace)
    if compared and "kind" not in test:
        test.update(kind="text", expected=compared[0], actual=compared[1])


def asserted(stack):
    """The values, expected and actual, that unittest's own assertion in `stack` compared."""
    for frame, _ in stack:
        name, held = frame.f_code.co_name, frame.f_locals
        if frame.f_globals.get("__name__") == "unittest.case" and name.startswith("assert") and "Not" not in name and "first" in held and "second" in held:
            return values(held["second"], held["first"])
    return None


def plain(message):
    return COLOURS.sub("", message)[:MESSAGE]


class Limited(io.StringIO):
    def write(self, text):
        if self.tell() + len(text) > LIMIT:
            raise OverflowError
        return super().write(text)


def values(expected, actual):
    """The texts of two values; `None` where they show no difference or cannot be shown."""
    try:
        texts = [v if type(v) is str else pretty(v) for v in (expected, actual)]
        if texts[0] == texts[1]:
            texts = [pretty(expected), pretty(actual)]
    except (KeyboardInterrupt, SystemExit):
        raise
    except BaseException:
        return None
    # A lone surrogate has no place in UTF-8, nor on the way from a worker.
    return [t.encode("utf-8", "replace").decode() for t in texts] if texts[0] != texts[1] and max(map(len, texts)) <= LIMIT else None


def pretty(value):
    out = Limited()
    pprint.PrettyPrinter(stream=out).pprint(value)
    return out.getvalue()[:-1]
