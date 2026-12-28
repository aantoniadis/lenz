// Bun's own debug adapter over stdin and stdout, for Lenz: build.sh makes lenz-bun-debug.js of it, which Lenz ships. The
// program runs in Lenz's terminal (`runInTerminal`) and is reached over Unix sockets in the folder given. A flag says so, not
// `BUN_INSPECT`: a Bun that the program starts would inherit that, find the socket taken and fail. A script of package.json
// takes only the variable.
//
// bun lenz-bun-debug.js <private folder>
import { UnixSignal, WebSocketDebugAdapter } from "./bun-debug-adapter-protocol/index.ts";

const [major, minor, patch] = Bun.version.split(".").map(part => parseInt(part));
if (major < 1 || (major === 1 && (minor < 3 || (minor === 3 && patch < 14)))) {
  console.error(`Debugging needs Bun 1.3.14 or newer, and this is Bun ${Bun.version}`);
  process.exit(1);
}

const folder = process.argv[2];
const url = `ws+unix://${folder}/bun`;
const adapter = new WebSocketDebugAdapter(url);
// Bun knows its files by their real paths, Lenz by those below the folder it opened.
let opened = "", real = "";
const moved = (path: any, from: string, to: string) => (typeof path === "string" && from !== to && (path + "/").startsWith(from + "/") ? to + path.slice(from.length) : path);

let seq = 0;
const send = (message: any) => {
  const { body } = message;
  for (const at of [...(body?.stackFrames ?? []), ...(body?.breakpoints ?? []), body?.breakpoint, body]) if (at?.source?.path) at.source.path = moved(at.source.path, real, opened);
  const text = JSON.stringify({ ...message, seq: ++seq });
  process.stdout.write(`Content-Length: ${Buffer.byteLength(text)}\r\n\r\n${text}`);
};
const answer = (request: any, more: any = {}) => send({ type: "response", request_seq: request.seq, command: request.command, success: true, ...more });
adapter.on("Adapter.response", (m: any) => send(m));
adapter.on("Adapter.event", (m: any) => send(m));
adapter.on("Adapter.error", (e: Error) => console.error(String(e)));

let asked: any;
const take = (m: any) => {
  if (m.type === "response") {
    if (!m.success) answer(asked, { success: false, message: m.message });
  } else if (m.command === "launch") {
    asked = m;
    const { args, cwd, script } = m.arguments;
    ({ opened = "", real = "" } = m.arguments);
    const signal = new UnixSignal(`${folder}/ready`);
    signal.once("Signal.received", async () => {
      signal.close();
      (await adapter.start(url)) ? answer(m) : answer(m, { success: false, message: "Bun's debugger did not answer" });
    });
    signal.ready.then(() => send({ type: "request", command: "runInTerminal", arguments: script ? { args, cwd, env: { BUN_INSPECT: `${url}?wait=1`, BUN_INSPECT_NOTIFY: signal.url } }
      : { args: [args[0], `--inspect-wait=${url}`, ...args.slice(1)], cwd, env: { BUN_INSPECT_NOTIFY: signal.url } } }));
  } else {
    // Without this the adapter lets the program go before it has the breakpoints.
    if (m.command === "initialize") m.arguments.supportsConfigurationDoneRequest = true;
    if (m.arguments?.source?.path) m.arguments.source.path = moved(m.arguments.source.path, opened, real);
    adapter.emit("Adapter.request", m);
  }
};

let input = Buffer.alloc(0);
process.stdin.on("data", data => {
  input = Buffer.concat([input, data]);
  for (;;) {
    const head = input.indexOf("\r\n\r\n");
    if (head < 0) return;
    const length = Number(/content-length: *(\d+)/i.exec(input.toString("latin1", 0, head))?.[1]);
    if (input.length < head + 4 + length) return;
    take(JSON.parse(input.toString("utf8", head + 4, head + 4 + length)));
    input = input.subarray(head + 4 + length);
  }
});
process.stdin.on("end", () => process.exit());
// The program ending under a request is no error.
process.on("unhandledRejection", () => {});
process.on("uncaughtException", e => console.error(String(e)));
