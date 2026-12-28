/** A test's or suite's titles, joined. */
const named = (task) => {
  const titles = [];
  for (let at = task; at && at.type !== 'module'; at = at.parent) titles.unshift(at.name);
  return titles;
};

module.exports = class {
  constructor() {
    let vitest;
    const place = (task) => ({ file: task.module.moduleId, name: named(task).join(APART), line: task.location?.line ?? 1 });
    /** Whether the run leaves the test out because of its name. */
    const left = (test) => {
      const pattern = test.project?.config?.testNamePattern ?? vitest?.config?.testNamePattern;
      return pattern && ![' ', ' > '].some((apart) => new RegExp(pattern).test(named(test).join(apart)));
    };
    const failed = (file, name, line, errors) => {
      if (errors?.length) broken(file, name, line, errors.map(message).join('\n'), frames(errors[0].stack));
    };
    const said = new Set();
    const loaded = (module) => {
      if (said.has(module) || !module.errors().length) return;
      said.add(module);
      failed(module.moduleId, unread(module.moduleId), undefined, module.errors());
    };
    Object.assign(this, safely({
      onInit(given) {
        vitest = given;
        say({ event: 'start', framework: 'vitest' });
      },
      onTestCaseReady(test) {
        if (!left(test)) say({ event: 'begin', ...place(test) });
      },
      onTestCaseResult(test) {
        const { state, errors = [], note } = test.result();
        if (state === 'skipped' && left(test)) return;
        const example = { event: 'example', ...place(test), status: state === 'skipped' && test.options.mode === 'todo' ? 'pending' : state, duration: (test.diagnostic()?.duration ?? 0) / 1000 };
        if (state === 'failed') {
          const [error] = errors;
          const asserted = errors.some((e) => e.name === 'AssertionError' || 'expected' in e);
          const compared = errors.find((e) => typeof e.expected === 'string' && typeof e.actual === 'string');
          Object.assign(example, { status: asserted ? 'failed' : 'error', message: errors.map(message).join('\n').slice(0, MESSAGE), backtrace: frames(error?.stack) }, compared && values(compared.expected, compared.actual));
        } else if (note) example.message = plain(note);
        say(example);
      },
      onTestSuiteResult(suite) {
        failed(suite.module.moduleId, named(suite).join(APART), suite.location?.line, suite.errors());
      },
      onTestModuleEnd: loaded,
      // Vitest 3 says there of a file that did not load.
      onTestRunEnd(modules) {
        modules.forEach(loaded);
      },
    }));
  }
};
