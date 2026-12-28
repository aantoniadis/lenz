module.exports = class {
  constructor(config) {
    const given = quietly(() => config.testNamePattern && new RegExp(config.testNamePattern, 'i'));
    // The results that were said when they came: a file's end brings all of its again.
    const told = new Map();
    const result = (file, test) => {
      const { status, failureMessages = [], failureDetails = [] } = test;
      const example = { event: 'example', file, name: [...test.ancestorTitles, test.title].join(APART), line: test.location?.line ?? 1, duration: (test.duration ?? 0) / 1000,
        status: { passed: 'passed', failed: 'failed', todo: 'pending' }[status] ?? 'skipped' };
      if (status === 'failed') {
        const [first = ''] = failureMessages;
        const compared = failureDetails.find((d) => d?.matcherResult)?.matcherResult;
        const text = (all) => plain(all).split(/\n\s+at /)[0].replace(/^Error: /, '');
        Object.assign(example, { status: compared || /^Error: expect\(/.test(plain(first)) ? 'failed' : 'error', message: failureMessages.map(text).join('\n').slice(0, MESSAGE), backtrace: frames(plain(first)) },
          compared && 'expected' in compared && 'actual' in compared && values(compared.expected, compared.actual));
      }
      say(example);
    };
    Object.assign(this, safely({
      onRunStart() {
        say({ event: 'start', framework: 'jest' });
      },
      onTestCaseStart(test, { ancestorTitles, title }) {
        say({ event: 'begin', file: test.path, name: [...ancestorTitles, title].join(APART), line: 1 });
      },
      onTestCaseResult(test, one) {
        told.set(test.path, (told.get(test.path) ?? new Set()).add(one.fullName));
        result(test.path, one);
      },
      onTestResult(test, all) {
        const said = told.get(test.path);
        told.delete(test.path);
        for (const one of all.testResults) {
          const left = one.status === 'pending' && given && !given.test(one.fullName);
          if (!left && !said?.has(one.fullName)) result(test.path, one);
        }
        const error = all.testExecError;
        if (error) broken(test.path, unread(test.path), undefined, plain(all.failureMessage || error.message).replace(/^\s*●.*\n+/, '').split(/\n\s+at /)[0].trim(), frames(error.stack));
      },
    }));
  }
};
