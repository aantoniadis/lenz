# Lenz's part of a run of unittest's tests, Django's too, loaded by the `sitecustomize` beside it. It follows the first
# result that begins a run, in this process only. The results of all runners end in the methods of `TestResult`.

import functools
import inspect
import time
from unittest import SkipTest, TestLoader, TestResult, loader

# Where the run begins: a test may change it.
FOLDER = os.getcwd()
CALLED = re.compile(r'^  File "(.+)", line (\d+)(?:, in (.+))?$', re.M)


class Results:
    def __init__(self, result, path):
        self.result, self.process = result, os.getpid()
        self.project = Project(FOLDER, FOLDER)
        self.report = Report(path, "unittest")
        self.running = self.test = None
        self.lines = {}

    def startTest(self, test):
        # What the loader makes for a file it could not import is no test.
        if not made(test):
            self.test = self.place(test)
            self.running = test
            self.report.write("begin", **self.test)
            self.began = time.perf_counter()

    def addSuccess(self, test):
        self.say(test, "passed")

    def addFailure(self, test, error):
        self.say(test, "failed", error)

    def addError(self, test, error):
        self.say(test, "error", error)

    def addSkip(self, test, reason):
        self.say(test, "skipped", message=str(reason))

    def addExpectedFailure(self, test, error):
        self.say(test, "pending")

    def addUnexpectedSuccess(self, test):
        self.say(test, "failed", message="Unexpected success")

    def addSubTest(self, test, part, error):
        if error:
            self.say(test, "failed" if issubclass(error[0], test.failureException) else "error", error, part=part)

    def addDuration(self, test, elapsed):
        if test is self.running:
            self.test["duration"] = elapsed

    def stopTest(self, test):
        # One that was interrupted has no result.
        if test is self.running and "status" in self.test:
            self.test.setdefault("duration", time.perf_counter() - self.began)
            self.report.example(**self.test)
        self.running = None

    def stopTestRun(self):
        self.report.finish()
        self.report.close()

    def say(self, test, status, error=None, message=None, part=None):
        # Where a part of a test is skipped, it stands for the test.
        whole = getattr(test, "test_case", test)
        part = part or (test if whole is not test else None)
        if made(whole):
            if error:
                self.unread(str(error[1]))
            return
        stack = list(traceback.walk_tb(error[2])) if error else []
        if error:
            message = plain("".join(traceback.format_exception_only(error[0], error[1])).strip())
        if part:
            message = "%s: %s" % (part._subDescription(), message)
        found = self.test if whole is self.running else self.set_up(whole, stack)
        add(found, status, message, self.project.frames(stack) if error else None, asserted(stack))
        if whole is not self.running:
            self.report.example(**found)

    def unread(self, text):
        """The result of a file that could not be imported, from the text of its error. In that of a test that is gone is none of
        the project's files."""
        own = self.project.own((file, int(line), label) for file, line, label in reversed(CALLED.findall(text)))
        if own:
            file = own[-1]["file"]
            self.report.example(file=file, name=file + ": cannot be imported", line=next(o["line"] for o in own if o["file"] == file), status="error", extent="package",
                                message=plain(text.strip().splitlines()[-1]), backtrace=[o for o in own if o["label"]])

    def set_up(self, holder, stack):
        """What a class or a module sets up or tears down for its tests."""
        what, _, of = holder.id().rstrip(")").partition(" (")
        parts = of.split(".")
        known = next(n for n in range(len(parts), 0, -1) if ".".join(parts[:n]) in sys.modules)
        module, names = sys.modules[".".join(parts[:known])], parts[known:]
        kind = functools.reduce(getattr, names, module)
        file = os.path.abspath(inspect.getsourcefile(kind))
        if names:
            return {"file": self.named(file), "name": "::".join(names), "line": self.line(kind)}
        line = next((n for frame, n in reversed(stack) if frame.f_code.co_filename == file), 1)
        return {"file": self.named(file), "name": "%s: %s" % (self.named(file), what), "line": line, "extent": "package"}

    def place(self, test):
        kind, method = type(test), test._testMethodName
        file = os.path.abspath(inspect.getsourcefile(kind))
        if not file.startswith(self.project.inside):
            return {"file": self.named(file), "name": test.id(), "line": 1}
        code = getattr(inspect.unwrap(getattr(test, method)), "__code__", None)
        here = code and os.path.abspath(code.co_filename) == file
        return {"file": self.named(file), "name": "::".join([*kind.__qualname__.split("."), method]), "line": code.co_firstlineno if here else self.line(kind)}

    def named(self, file):
        return os.path.relpath(file, FOLDER)

    def line(self, kind):
        """The line of the class that has a test it does not hold itself; the first for one that `type()` made."""
        if kind not in self.lines:
            self.lines[kind] = 1
            with suppress(Exception):
                self.lines[kind] = inspect.getsourcelines(kind)[1]
        return self.lines[kind]


def made(test):
    return type(test).__module__ == "unittest.loader"


def follow():
    followed = []

    def wrap(name):
        own, ours = getattr(TestResult, name), getattr(Results, name)

        @functools.wraps(own)
        def wrapped(self, *args, **more):
            for results in followed:
                if results.result is self and results.process == os.getpid():
                    with suppress(Exception):
                        ours(results, *args, **more)
            return own(self, *args, **more)

        setattr(TestResult, name, wrapped)

    for name in vars(Results):
        if name[0] != "_" and hasattr(TestResult, name):
            wrap(name)
    begin = TestResult.startTestRun

    @functools.wraps(begin)
    def begun(self):
        # A test may run others, which have no part in this report: only the first finds the name.
        path = os.environ.pop("LENZ_TEST_REPORT", None)
        if path:
            with suppress(Exception):
                followed.append(Results(self, path))
        return begin(self)

    TestResult.startTestRun = begun


def load():
    """One file named by itself that cannot be imported does not end the run: it fails as `discover` has it fail."""
    own = TestLoader.loadTestsFromName

    @functools.wraps(own)
    def loaded(self, name, module=None):
        try:
            return own(self, name, module)
        except SkipTest as e:
            return loader._make_skipped_test(name, e, self.suiteClass)
        except Exception as e:
            text = "Failed to import test module: %s\n%s" % (name, "".join(traceback.format_exception(type(e), e, e.__traceback__.tb_next)))
            suite, message = loader._make_failed_test(name, ImportError(text), self.suiteClass, text)
            self.errors.append(message)
            return suite

    TestLoader.loadTestsFromName = loaded


follow()
load()
