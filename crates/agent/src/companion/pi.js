// pi's side of Lenz, an extension Lenz writes into its private folder and starts pi with. A first line names the port and the
// tools (`LENZ`). Everything goes over the one WebSocket, never by `fetch`, which may take a request through a proxy.
import { isAbsolute, relative, resolve } from "node:path";

/// The longest pi waits for each kind of answer, a little more than Lenz takes.
const REPORT = 1000, PROBLEMS = 1500;
/// Problems named after one edit.
const NAMED = 10;

/// A name goes into the prompt as if pasted: a control character in it must not end the paste.
const clean = (text) => String(text).replace(/[\x00-\x1f\x7f-\x9f]/g, "\ufffd");

const host = (address) => {
  try { return new URL(address).hostname; } catch { return ""; }
};

export default function (pi) {
  const token = process.env.LENZ_TOKEN;
  if (!token) return;
  let socket, selected, calls = 0;
  const waiting = new Map(), before = new Map();

  const send = (message) => {
    if (socket?.readyState !== WebSocket.OPEN) return false;
    socket.send(JSON.stringify({ jsonrpc: "2.0", ...message }));
    return true;
  };
  /// Asks Lenz; undefined when no answer comes.
  const ask = (method, params, wait, signal) => new Promise((done) => {
    const id = ++calls;
    const end = (answer) => {
      clearTimeout(timer);
      signal?.removeEventListener("abort", stop);
      waiting.delete(id);
      done(answer);
    };
    const stop = () => end(undefined), timer = setTimeout(stop, wait);
    signal?.addEventListener("abort", stop);
    waiting.set(id, end);
    if (signal?.aborted || !send({ id, method, params })) stop();
  });

  const shown = (ctx, file) => {
    const name = relative(ctx.cwd, file);
    return clean(name && !name.startsWith("..") && !isAbsolute(name) ? name : file);
  };
  const lines = (first, last) => (first === last ? `line ${first}` : `lines ${first}-${last}`);
  const selection = (ctx) => selected && `${shown(ctx, selected.file)}, ${lines(selected.first, selected.last)}`;
  /// What goes along with the next prompt stands in pi's footer.
  const footer = (ctx) => {
    if (ctx.hasUI) ctx.ui.setStatus("lenz", socket ? ["Lenz", selection(ctx)].filter(Boolean).join(": ") : undefined);
  };
  const model = (of) => of && send({ method: "lenz/model", params: { name: of.id, provider: of.provider, host: host(of.baseUrl) } });

  const told = (ctx, { method, params }) => {
    if (method === "selection_changed") {
      const { start, end, isEmpty } = params.selection;
      // A selection that ends at the start of a line has nothing of that line.
      const last = end.character === 0 && end.line > start.line ? end.line : end.line + 1;
      selected = isEmpty ? undefined : { file: params.filePath, first: start.line + 1, last };
      footer(ctx);
    } else if (method === "at_mentioned" && ctx.hasUI) {
      const name = shown(ctx, params.filePath);
      const at = params.lineStart === undefined ? "" : ` (${lines(params.lineStart + 1, params.lineEnd + 1)})`;
      ctx.ui.pasteToEditor(`@${/\s/.test(name) ? `"${name}"` : name}${at} `);
    }
  };

  const open = (ctx) => {
    const mine = new WebSocket(`ws://127.0.0.1:${LENZ.port}`, { protocols: ["mcp"], headers: { "x-claude-code-ide-authorization": token, "x-lenz-agent": "pi" } });
    socket = mine;
    mine.onopen = () => {
      send({ method: "ide_connected", params: { pid: process.pid } });
      model(ctx.model);
      footer(ctx);
    };
    mine.onmessage = ({ data }) => {
      if (socket !== mine) return;
      const message = JSON.parse(data);
      if (message.method) told(ctx, message); else waiting.get(message.id)?.(message.result);
    };
    mine.onerror = () => {};
    mine.onclose = () => {
      if (socket !== mine) return;
      socket = selected = undefined;
      for (const end of [...waiting.values()]) end(undefined);
      footer(ctx);
    };
  };

  const edited = (event, ctx) => ["edit", "write"].includes(event.toolName) && event.input?.path
    ? resolve(ctx.cwd, String(event.input.path).replace(/^@/, "")) : undefined;
  const problems = async (file) => {
    const answer = await ask("tools/call", { name: "getDiagnostics", arguments: { uri: file } }, PROBLEMS);
    return answer ? JSON.parse(answer.content[0].text).flatMap((found) => found.diagnostics) : [];
  };

  pi.on("resources_discover", () => ({ skillPaths: LENZ.skills }));
  pi.on("session_start", (_, ctx) => open(ctx));
  // Also before a reload and before another session, which start this anew.
  pi.on("session_shutdown", () => {
    const old = socket;
    socket = undefined;
    old?.close();
  });
  pi.on("model_select", (event) => { model(event.model); });

  pi.on("before_agent_start", async (_, ctx) => {
    const unsaved = (await ask("lenz/report", { working: true }, REPORT))?.unsaved;
    const said = [selected && `The user has selected this in Lenz: ${selection(ctx)}.`, unsaved].filter(Boolean);
    if (said.length) return { message: { customType: "lenz", content: said.join("\n"), display: false } };
  });
  pi.on("agent_settled", () => { send({ method: "lenz/report", params: { working: false } }); });

  // The errors an edit brings, as Claude Code is told of them.
  pi.on("tool_call", async (event, ctx) => {
    const file = edited(event, ctx);
    if (file) before.set(event.toolCallId, await problems(file));
  });
  pi.on("tool_result", async (event, ctx) => {
    const old = before.get(event.toolCallId), file = edited(event, ctx);
    before.delete(event.toolCallId);
    if (!old || !file || event.isError) return;
    const known = old.map((problem) => problem.message);
    const fresh = (await problems(file)).filter(({ message }) => {
      const at = known.indexOf(message);
      if (at >= 0) known.splice(at, 1);
      return at < 0;
    });
    if (!fresh.length) return;
    const more = fresh.length > NAMED ? [`and ${fresh.length - NAMED} more`] : [];
    const text = [`Lenz finds this in ${shown(ctx, file)} since the edit:`, ...fresh.slice(0, NAMED).map((p) => `line ${p.range.start.line + 1}: ${p.severity}: ${p.message}`), ...more].join("\n");
    return { content: [...event.content, { type: "text", text }], structuredContent: event.structuredContent };
  });

  for (const { call, wait, tool } of LENZ.tools) pi.registerTool({
    ...tool,
    async execute(_, given, signal) {
      const answer = await ask("tools/call", { name: call, arguments: given }, wait, signal);
      if (!answer) throw new Error("Lenz does not answer. It may be closed, or its AI Features off. Go on in the terminal.");
      return { content: answer.content, isError: answer.isError, details: undefined };
    },
  });
}
