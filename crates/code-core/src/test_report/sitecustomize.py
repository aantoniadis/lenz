"""Lenz's way into a run of unittest or Django: Python loads the first `sitecustomize` of its path as it starts.

The next one, the system's or the project's own, runs as if this one were not there. Then Lenz's reporter is loaded, in a run
that has one to load (`test_report.rs`). Python 3.8.
"""

import os
import sys


def hand_over():
    here = os.path.dirname(os.path.abspath(__file__))
    sys.path[:] = [p for p in sys.path if os.path.abspath(p) != here]
    own = sys.modules.pop("sitecustomize")
    try:
        import sitecustomize  # noqa: F401
    except ImportError as e:
        if e.name != "sitecustomize":
            raise
    finally:
        # Python looks for the name when this file is done.
        sys.modules.setdefault("sitecustomize", own)


def report():
    folder = os.environ.get("LENZ_TEST_REPORT") and os.environ.get("LENZ_TEST_REPORTER")
    if folder:
        sys.path.insert(0, folder)
        try:
            import lenz_unittest  # noqa: F401
        except Exception:
            pass
        finally:
            sys.path.remove(folder)


try:
    hand_over()
finally:
    report()
