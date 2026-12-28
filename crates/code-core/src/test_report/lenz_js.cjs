// Lenz's part of a run of JavaScript tests: a line of JSON for each test that begins and each that ends, in the file that
// LENZ_TEST_REPORT names (`test_report.rs` reads them). It never changes what the run prints or how it ends: an error of its
// own is kept to itself, and a report that cannot be written is given up. Node 18.
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const util = require('node:util');
const url = require('node:url');

// A longer value is not kept: nobody reads it, and it would wait for its text.
const LIMIT = 1 << 20;
const MESSAGE = 64 << 10;
const FRAMES = 50;
const APART = ' › ';

let out;
const quietly = (work) => { try { return work(); } catch { return undefined; } };
quietly(() => { if (process.env.LENZ_TEST_REPORT) out = fs.openSync(process.env.LENZ_TEST_REPORT, 'a'); });
// A test may run tests itself, which have no part in this report.
delete process.env.LENZ_TEST_REPORT;

const say = (event) => {
  if (out === undefined) return;
  try { fs.writeSync(out, JSON.stringify(event) + '\n'); } catch { out = undefined; }
};
/** A runner's methods, none of which may fail. */
const safely = (methods) => Object.fromEntries(Object.entries(methods).map(([name, method]) => [name, (...given) => quietly(() => method(...given))]));
const plain = (text) => util.stripVTControlCharacters(String(text ?? '')).slice(0, MESSAGE);
const local = (file) => file?.startsWith('file:') ? url.fileURLToPath(file) : file;

/** The project's own places in an error's stack, the innermost first. */
const frames = (stack) => {
  const found = [];
  for (const line of String(stack ?? '').split('\n')) {
    const [, label, at] = /^\s*at (?:(.*?) \()?((?:file:\/\/|\/|[A-Za-z]:[\\/]).*?:\d+(?::\d+)?)\)?$/.exec(line) ?? [];
    const [, file, number] = /^(.*?):(\d+)(?::\d+)?$/.exec(at ?? '') ?? [];
    if (file && !/[\\/]node_modules[\\/]/.test(file) && found.length < FRAMES) found.push({ file: quietly(() => local(file)) ?? file, line: Number(number), label: label ?? '' });
  }
  return found;
};

/** Two values that should be the same, as texts to compare: JSON where that says all of both. */
const values = (expected, actual) => quietly(() => {
  const json = (value) => {
    if (value === null || typeof value !== 'object') return undefined;
    const text = quietly(() => JSON.stringify(value, null, 2));
    return text !== undefined && util.isDeepStrictEqual(JSON.parse(text), value) ? text : undefined;
  };
  const shown = (value) => util.inspect(value, { depth: 20, maxArrayLength: 10000, maxStringLength: LIMIT, breakLength: 80, compact: false });
  const strings = typeof expected === 'string' && typeof actual === 'string';
  let kind = 'json', texts = strings ? [] : [json(expected), json(actual)];
  if (texts.length < 2 || texts.includes(undefined)) {
    kind = 'text';
    texts = strings ? [expected, actual] : [shown(expected), shown(actual)];
  }
  if (texts[0] === texts[1]) return {};
  return { kind, expected: texts[0].slice(0, LIMIT), actual: texts[1].slice(0, LIMIT), truncated: texts.some((text) => text.length > LIMIT) };
}) ?? {};

/** What an error says, without the places it names. */
const message = (error) => {
  const text = plain(error?.message || error?.stack || error);
  return error?.name && !/^(Assertion)?Error$/.test(error.name) && !text.startsWith(error.name) ? `${error.name}: ${text}` : text;
};

/** What keeps a file, or all tests of a suite, from running. */
const broken = (file, name, line, text, backtrace) => {
  const own = backtrace.find((frame) => frame.file === file);
  say({ event: 'example', extent: 'package', file, name, line: line ?? own?.line ?? 1, status: 'error', message: text, backtrace });
};
const unread = (file) => `${path.relative(process.cwd(), file)}: did not load`;
