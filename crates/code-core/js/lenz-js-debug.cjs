// Makes one debugger of js-debug's many. js-debug gives each process and worker thread of a program a session of its own,
// each over its own connection; Lenz speaks to this script over its input and output as to a debugger with a thread for
// each. js-debug's server runs in this process, on a socket in the folder given, and goes with it.
//
// node lenz-js-debug.cjs <dapDebugServer.js> <private folder>
'use strict';
const net = require('node:net');
const [server, folder] = process.argv.slice(2);
if (parseInt(process.versions.node) < 20) {
  console.error(`js-debug needs Node 20 or newer, and this is Node ${process.versions.node}`);
  process.exit(1);
}
/** What the numbers of a session's frames and values are moved by, for each session. */
const SHIFT = 2 ** 32;

/** Calls `take` with each message of `stream`; gives what writes one to `out`. */
function wire(stream, out, take) {
  let input = Buffer.alloc(0);
  stream.on('data', data => {
    input = Buffer.concat([input, data]);
    for (;;) {
      const head = input.indexOf('\r\n\r\n');
      if (head < 0) return;
      const length = Number(/content-length: *(\d+)/i.exec(input.toString('latin1', 0, head))?.[1]);
      if (input.length < head + 4 + length) return;
      const message = JSON.parse(input.toString('utf8', head + 4, head + 4 + length));
      input = input.subarray(head + 4 + length);
      take(message);
    }
  });
  let seq = 0;
  return message => {
    const body = JSON.stringify({ ...message, seq: ++seq });
    out.write(`Content-Length: ${Buffer.byteLength(body)}\r\n\r\n${body}`);
    return seq;
  };
}

const lenz = wire(process.stdin, process.stdout, take);
const answer = (m, body, more) => lenz({ type: 'response', request_seq: m.seq, command: m.command, success: true, body, ...more });
const event = (name, body) => lenz({ type: 'event', event: name, body });

let first, launch, root, ran = () => {}, pausing = false, leaving = false, ids = 0;
/** The sessions of the program's processes and threads, by the number Lenz knows them by. */
const children = new Map();
/** The breakpoints of each file, as Lenz sent them and with the ids it knows them by. */
const files = new Map();
let exceptions = { filters: [] };
/** Node knows its files by their real paths, Lenz by those below the folder it opened. */
let opened = '', real = '';
const moved = (path, from, to) => (from !== to && `${path}/`.startsWith(`${from}/`) ? to + path.slice(from.length) : path);
const words = m => m.body?.error?.format ?? m.message ?? 'it failed';
const ENDED = { success: false, message: 'that process has ended' };

/** One of js-debug's sessions. `n` is 0 for the first, which holds no program. */
class Session {
  constructor(n, configuration) {
    Object.assign(this, { n, name: configuration.name, waits: new Map(), bound: new Map(), ready: false });
    const socket = net.connect(`${folder}/s`);
    this.write = wire(socket, socket, m => this.take(m));
    socket.on('error', () => {});
    socket.on('close', () => this.gone());
    this.ask('initialize', { ...first.arguments, supportsStartDebuggingRequest: true }, () => {
      this.ask(configuration.request, configuration, m => { if (!n && !m.success) answer(launch, undefined, { success: false, message: words(m) }); });
    });
  }
  ask(command, args, then = () => {}) { this.waits.set(this.write({ type: 'request', command, arguments: args }), then); }
  take(m) {
    if (m.type === 'response') { const then = this.waits.get(m.request_seq); this.waits.delete(m.request_seq); return then?.(m); }
    if (m.type === 'request') return this.asked(m);
    const body = m.body ?? {};
    switch (m.event) {
      case 'initialized': return this.n ? this.configure() : event('initialized');
      case 'stopped':
        // Each process answers Pause, and one is shown. Of a `debugger;` js-debug says the same, and nobody asked.
        if (body.reason === 'pause' && this.pausing) { this.pausing = false; if (!pausing) return this.ask('continue', { threadId: body.threadId }); pausing = false; }
        this.pausing = false;
        this.thread = body.threadId;
        if (body.reason === 'exception') return this.thrown(body);
        return event('stopped', { ...body, threadId: this.n, hitBreakpointIds: undefined, allThreadsStopped: false });
      case 'breakpoint': return this.breakpoint(body.breakpoint);
      case 'thread': if (body.reason === 'started') this.thread = body.threadId; return;
      case 'terminated': return this.n ? this.gone() : event('terminated');
    }
  }
  asked(m) {
    const reply = more => this.write({ type: 'response', request_seq: m.seq, command: m.command, success: true, ...more });
    if (m.command === 'startDebugging') {
      const n = ++ids, { request, configuration } = m.arguments;
      children.set(n, new Session(n, { ...configuration, request }));
      reply();
      return event('thread', { reason: 'started', threadId: n });
    }
    if (m.command !== 'runInTerminal') return reply({ success: false });
    ran = reply;
    // Else any user of the computer could read at the program's port how to run code in it.
    const env = { ...m.arguments.env };
    env.NODE_OPTIONS = `${(env.NODE_OPTIONS ?? '').replace(/(^|\s)--inspect-publish-uid=\S+/g, '')} --inspect-publish-uid=stderr`;
    lenz({ type: 'request', command: 'runInTerminal', arguments: { ...m.arguments, env } });
  }
  /** An error at the top of a module comes from Node's own code, twice, where nothing of the program is left: Node says it. */
  thrown(body) {
    this.ask('stackTrace', { threadId: body.threadId, startFrame: 0, levels: 50 }, m => {
      if (!(m.body?.stackFrames ?? []).some(f => f.source && !f.source.sourceReference)) return this.ask('continue', { threadId: body.threadId });
      // Without js-debug's "Paused on exception": Lenz asks which.
      event('stopped', { ...body, description: undefined, threadId: this.n, allThreadsStopped: false });
    });
  }
  configure() {
    if (this.ready) return;
    this.ready = true;
    for (const path of files.keys()) this.breakpoints(path);
    this.ask('setExceptionBreakpoints', exceptions);
    this.ask('configurationDone', {});
  }
  breakpoints(path) {
    const { list, version } = files.get(path);
    this.ask('setBreakpoints', { source: { path }, breakpoints: list.map(({ id, ...b }) => b) }, m => {
      if (files.get(path).version !== version) return;
      (m.body?.breakpoints ?? []).forEach((b, i) => { this.bound.set(b.id, list[i]?.id); this.breakpoint(b); });
    });
  }
  /** Only what is good news: another process may not have loaded the file. */
  breakpoint(b) { const id = this.bound.get(b?.id); if (id && b.verified) event('breakpoint', { reason: 'changed', breakpoint: { id, verified: true, line: b.line } }); }
  gone() {
    // What it was asked and never said.
    for (const then of this.waits.values()) then(ENDED);
    this.waits.clear();
    if (children.delete(this.n)) event('thread', { reason: 'exited', threadId: this.n });
    if (leaving && !children.size) event('terminated');
  }
}

/** What of an answer holds numbers and paths of its session's, and what Lenz is given in their place. */
function renumber(s, body) {
  for (const f of body?.stackFrames ?? []) {
    f.id += s.n * SHIFT;
    // js-debug cuts an object that says what it holds: `Timeout {.tick`.
    f.name = f.name.replace(/ \{\./, '.');
    // Node's own code and what was evaluated are no files.
    if (f.source?.sourceReference) delete f.source;
    if (f.source?.path) f.source.path = moved(f.source.path, real, opened);
  }
  // A value without a number has nothing in it.
  for (const v of [body, ...(body?.scopes ?? body?.variables ?? [])]) if (v?.variablesReference) v.variablesReference += s.n * SHIFT;
  return body;
}

function take(m) {
  if (m.type === 'response') return ran({ success: m.success, message: m.message, body: m.body });
  const a = m.arguments ?? {};
  switch (m.command) {
    case 'initialize': first = m; return listening(() => answer(m, CAPABLE));
    case 'launch': {
      launch = m;
      const { opened: from = '', real: to = '', ...program } = a;
      [opened, real] = [from, to];
      root = new Session(0, { type: 'pwa-node', name: 'program', console: 'integratedTerminal', ...program, request: 'launch' });
      return;
    }
    case 'setBreakpoints': {
      const path = moved(a.source.path, opened, real), list = (a.breakpoints ?? []).map(b => ({ ...b, id: ++ids }));
      files.set(path, { list, version: ++ids });
      answer(m, { breakpoints: list.map(b => ({ id: b.id, verified: false, line: b.line })) });
      for (const s of children.values()) if (s.ready) s.breakpoints(path);
      return;
    }
    case 'setExceptionBreakpoints':
      exceptions = a;
      for (const s of children.values()) if (s.ready) s.ask(m.command, a);
      return answer(m);
    case 'configurationDone': root.ask(m.command, a); answer(m); return answer(launch);
    case 'threads': return answer(m, { threads: [...children.values()].map(s => ({ id: s.n, name: s.name })) });
    case 'pause':
      pausing = true;
      for (const s of children.values()) { s.pausing = true; s.ask('pause', { threadId: s.thread ?? 0 }); }
      return answer(m);
    // js-debug itself does not always answer that.
    case 'disconnect': leaving = true; root?.ask(m.command, a); return answer(m);
  }
  // The rest is one session's, told by the number it was given for a thread, a frame or a value.
  const number = a.frameId ?? a.variablesReference;
  // A value asked for while the program runs has none of them: the process that began last says it.
  const s = number === undefined && m.command === 'evaluate' ? [...children.values()].at(-1) : children.get(number === undefined ? a.threadId : Math.floor(number / SHIFT));
  if (!s) return answer(m, undefined, ENDED);
  const inner = { ...a };
  if (a.threadId !== undefined) inner.threadId = s.thread ?? 0;
  for (const key of ['frameId', 'variablesReference']) if (a[key] !== undefined) inner[key] = a[key] % SHIFT;
  s.ask(m.command, inner, r => answer(m, renumber(s, r.body), r.success ? {} : { success: false, message: words(r), body: undefined }));
}

const CAPABLE = { supportsConfigurationDoneRequest: true, supportsConditionalBreakpoints: true, supportsHitConditionalBreakpoints: true, supportsLogPoints: true, supportsExceptionInfoRequest: true,
  exceptionBreakpointFilters: [{ filter: 'all', label: 'Caught Exceptions' }, { filter: 'uncaught', label: 'Uncaught Exceptions' }] };

/** Starts js-debug's server here, and calls `then` once it listens. */
function listening(then) {
  // It says so there, where Lenz reads messages.
  console.log = console.info = () => {};
  // Its own sockets go to the private folder too, unless their names (37 characters more) would be too long for one.
  if (folder.length <= 66) process.env.TMPDIR = folder;
  process.argv = [process.argv[0], server, `${folder}/s`];
  require(server);
  const look = () => { const s = net.connect(`${folder}/s`, () => { s.destroy(); then(); }); s.on('error', () => setTimeout(look, 10)); };
  look();
}
process.stdin.on('end', () => process.exit());
