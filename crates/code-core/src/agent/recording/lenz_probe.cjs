// Lenz's Recording probe helper for JavaScript and TypeScript (Node 18 or later; TypeScript with Node's type
// stripping, 22.6 or later). A Recording's driver requires it (its path is in LENZ_PROBE_HELPER) and runs the call it
// observes in `await probe.record(() => ...)`. While that runs, a worker thread debugs this one through Node's
// inspector: it sets a breakpoint at each watched step, and when one pauses it steps over the line and reads the
// step's names in the same frame once that frame is on another line (after an await too). A breakpoint V8 moves off
// its line (a function's own line, to its first statement) reads its names as the function starts: its parameters.
// Values are read with util.inspect, capped at 500 characters, and written as JSON lines to the file in
// LENZ_PROBE_FILE; a line that runs again is another hit. The steps come from the JSON file in LENZ_PROBE_STEPS:
// [{"file": absolute path, "line": from 1, "name": "count"}]. A name is a variable or a dotted path (this.total).
// TypeScript that needs more than stripping types (enums, namespaces, decorators' metadata) is not supported: its
// lines would move. Lenz removes this file with the rest of the Recording's private folder.
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const { pathToFileURL } = require('node:url');
const { Worker } = require('node:worker_threads');
const util = require('node:util');

const MAX_TEXT = 500;
// A step's value: its variable, then each property of a dotted path through data properties only, so reading a step
// runs no getter (a getter's or a missing property's step is left unread).
globalThis.__lenzInspect = (v, ...props) => {
  for (const k of props) {
    let o = v, d;
    while (o != null && !(d = Object.getOwnPropertyDescriptor(o, k))) o = Object.getPrototypeOf(o);
    if (!d || !('value' in d)) throw new Error('not a value');
    v = d.value;
  }
  const s = util.inspect(v, { depth: 2, breakLength: Infinity, maxArrayLength: 20, maxStringLength: MAX_TEXT });
  return s.length > MAX_TEXT ? s.slice(0, MAX_TEXT) + '…' : s;
};

const WORKER = `
const inspector = require('node:inspector');
const fs = require('node:fs');
const { parentPort, workerData } = require('node:worker_threads');
const { steps, out, maxHits, helperUrl } = workerData;
// Listening keeps the worker alive while the main thread runs.
// Pauses and the stop are handled one at a time, in order: a step sent after the debugger stopped would abort Node.
let queue = Promise.resolve();
const inTurn = (f) => { queue = queue.then(f, f); return queue; };
let stopped = false;
parentPort.on('message', (m) => { if (m === 'stop') inTurn(async () => { stopped = true; await post('Debugger.disable').catch(() => {}); session.disconnect(); parentPort.postMessage('stopped'); }); });
const session = new inspector.Session();
session.connectToMainThread();
const post = (method, params) => new Promise((resolve, reject) => session.post(method, params || {}, (e, r) => e ? reject(e) : resolve(r)));
// By breakpoint id: the step's file, line (1-based) and names, and whether it was moved (to a function's first statement).
const byId = new Map();
const hits = new Map();
let written = 0;
const pending = [];
// a.b.c reads a, then b and c through __lenzInspect; steps() kept only names that match its pattern, so no other code is built.
const inspectOf = (name) => { const [first, ...rest] = name.split('.'); return '__lenzInspect(' + [first, ...rest.map((p) => JSON.stringify(p))].join(', ') + ')'; };
async function write(step, frame) {
  for (const name of step.names) {
    let r;
    try {
      r = await post('Debugger.evaluateOnCallFrame', { callFrameId: frame.callFrameId, expression: inspectOf(name), silent: true, returnByValue: true });
    } catch { continue; }
    if (!r || r.exceptionDetails || !r.result || typeof r.result.value !== 'string') continue; // not in scope
    const key = step.file + ':' + step.line + ' ' + name;
    const hit = (hits.get(key) || 0) + 1;
    hits.set(key, hit);
    if (++written > maxHits) continue;
    fs.appendFileSync(out, JSON.stringify({ anchor: step.file + ':' + step.line, name, value: r.result.value, hit }) + '\\n');
  }
}
// A frame's function, to find it again: after an await it resumes on another stack.
const fnOf = (f) => f.functionLocation ? f.functionLocation.scriptId + ':' + f.functionLocation.lineNumber + ':' + f.functionLocation.columnNumber : f.functionName + '@' + f.location.scriptId;
session.on('Debugger.paused', ({ params }) => inTurn(() => paused(params)));
async function paused(params) {
  if (stopped) return;
  try {
    const frames = params.callFrames;
    const top = frames[0];
    const line = top.location.lineNumber + 1;
    // Back in the helper: the recorded call has ended, and a step still pending left its function by an exception.
    if (top.url === helperUrl) pending.length = 0;
    // A pending line has run once its function's frame is on top on another line, or at its return. While the frame
    // is lower on the stack, the line's own calls are running; while it is not on the stack, it awaits.
    for (let i = pending.length - 1; i >= 0; i--) {
      const p = pending[i];
      if (fnOf(top) === p.fn && top.location.scriptId === p.scriptId && (line !== p.step.line || top.returnValue)) {
        pending.splice(i, 1);
        await write(p.step, top);
      }
    }
    for (const id of params.hitBreakpoints || []) {
      const step = byId.get(id);
      if (!step) continue;
      if (step.moved) await write(step, top);
      else if (!pending.some((p) => p.step === step && p.fn === fnOf(top))) pending.push({ step, fn: fnOf(top), scriptId: top.location.scriptId });
    }
  } finally {
    await post(pending.length ? 'Debugger.stepOver' : 'Debugger.resume').catch(() => {});
  }
}
(async () => {
  await post('Debugger.enable');
  for (const s of steps) {
    const r = await post('Debugger.setBreakpointByUrl', { lineNumber: s.line - 1, url: s.url });
    const moved = (r.locations || []).some((l) => l.lineNumber + 1 !== s.line);
    byId.set(r.breakpointId, { ...s, moved });
  }
  parentPort.postMessage('ready');
})().catch((e) => parentPort.postMessage('error: ' + e.message));
`;

function steps() {
  const byPlace = new Map();
  for (const s of JSON.parse(fs.readFileSync(process.env.LENZ_PROBE_STEPS, 'utf8'))) {
    if (typeof s.name !== 'string' || !/^[A-Za-z_$][\w$]*(\.[A-Za-z_$][\w$]*)*$/.test(s.name) || !Number.isInteger(s.line)) continue;
    const files = new Set([path.resolve(s.file)]);
    try { files.add(fs.realpathSync(s.file)); } catch {}
    for (const f of files) {
      const key = f + ':' + s.line;
      if (!byPlace.has(key)) byPlace.set(key, { file: s.file, line: s.line, url: pathToFileURL(f).href, names: [] });
      byPlace.get(key).names.push(s.name);
    }
  }
  return [...byPlace.values()];
}

async function record(fn) {
  const worker = new Worker(WORKER, { eval: true, workerData: { steps: steps(), out: process.env.LENZ_PROBE_FILE, maxHits: 5000, helperUrl: pathToFileURL(__filename).href } });
  const message = () => new Promise((resolve) => {
    const done = (m) => { worker.off('message', done); worker.off('error', failed); worker.off('exit', exited); resolve(m); };
    const failed = (e) => done('error: ' + (e && e.message));
    const exited = (c) => done('exit ' + c);
    worker.on('message', done); worker.on('error', failed); worker.on('exit', exited);
  });
  const ready = await message();
  if (ready !== 'ready') throw new Error("Lenz's probe helper could not start: " + ready);
  try {
    return await fn();
  } finally {
    worker.postMessage('stop');
    await message();
    await worker.terminate();
  }
}

module.exports = { record };
