// What Node says of a test that `--test-name-pattern` leaves out, before 22.
const LEFT = 'test name does not match pattern';

module.exports = async function* (events) {
  say({ event: 'start', framework: 'node' });
  // What stands above the test that runs, by depth: its title, and whether it holds others.
  const above = [];
  const errors = new Map();
  for await (const { type, data } of events) {
    quietly(() => {
      const file = data.file && path.resolve(local(data.file));
      if (type === 'test:stderr') {
        const before = errors.get(file) ?? '';
        if (before.length < MESSAGE) errors.set(file, before + data.message);
        return;
      }
      if (!/^test:(start|pass|fail)$/.test(type) || !file) return;
      const depth = data.nesting;
      // A file without tests, or one that ends with an error, stands for itself.
      const whole = depth === 0 && path.resolve(local(data.name)) === file;
      if (type === 'test:start') {
        if (depth > 0 && above[depth - 1]) above[depth - 1].holds = true;
        above.length = depth;
        above[depth] = { title: data.name, holds: false };
        if (!whole) say({ event: 'begin', file, name: above.map((a) => a.title).join(APART), line: data.line ?? 1 });
        return;
      }
      const { duration_ms: ms = 0, error, type: kind } = data.details ?? {};
      if (whole) {
        if (type === 'test:pass') return;
        const text = plain(errors.get(file));
        const [found] = /^\S*(?:Error|Exception)\b.*:[^]*?(?=\n\s+at |$)/m.exec(text) ?? [];
        broken(file, unread(file), undefined, found ?? (text.trim().split('\n').slice(-20).join('\n') || message(error)), frames(text));
        return;
      }
      const name = [...above.slice(0, depth).map((a) => a.title), data.name].join(APART);
      const holds = above[depth]?.holds;
      above.length = depth;
      const cause = error?.cause && typeof error.cause === 'object' ? error.cause : error;
      if (error?.failureType === 'hookFailed' && kind === 'suite') {
        say({ event: 'end', file, name });
        broken(file, name, data.line, message(cause), frames(cause.stack));
        return;
      }
      if (data.skip === LEFT || kind === 'suite') {
        say({ event: 'end', file, name });
        return;
      }
      const example = { event: 'example', file, name, line: data.line ?? 1, duration: ms / 1000, status: 'passed' };
      // Its own tests say what failed.
      if (holds && (type === 'test:pass' || error?.failureType === 'subtestsFailed')) example.extent = 'outer';
      if (data.skip !== undefined && data.skip !== false || error?.failureType === 'cancelledByParent') example.status = 'skipped';
      else if (data.todo !== undefined && data.todo !== false) example.status = 'pending';
      else if (type === 'test:fail') {
        const asserted = cause?.code === 'ERR_ASSERTION';
        Object.assign(example, { status: asserted || example.extent ? 'failed' : 'error', message: message(cause), backtrace: frames(cause?.stack) });
        if (asserted && !/^not/.test(cause.operator ?? '') && 'expected' in cause) Object.assign(example, values(cause.expected, cause.actual));
      }
      const why = [data.skip, data.todo].find((reason) => typeof reason === 'string' && reason);
      if (why && example.status !== 'failed') example.message = plain(why);
      say(example);
    });
  }
};
