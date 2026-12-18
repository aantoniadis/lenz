// Lenz's tools for pi, and the check that the model gets no others. Lenz writes this file beside its bridge file and
// starts pi with it. It talks to that Lenz as an MCP client does, one JSON-RPC message a line, with no process between.
import { readFileSync, rmdirSync, rmSync } from "node:fs";
import { connect } from "node:net";
import { tmpdir } from "node:os";

const PREFIX = "lenz_";

export default async function (pi) {
  const [address, token] = readFileSync(new URL("bridge", import.meta.url), "utf8").split("\n");
  const socket = connect(Number(address.split(":").pop()), "127.0.0.1");
  const waiting = new Map();
  let next = 0, rest = "", gone = null;
  const end = (why) => {
    gone ??= new Error(why);
    for (const { reject } of waiting.values()) reject(gone);
    waiting.clear();
  };
  socket.on("error", (e) => end(`Lenz's tools are gone: ${e.message}`));
  socket.on("close", () => end("Lenz closed its tools"));
  socket.setEncoding("utf8");
  socket.on("data", (text) => {
    const lines = (rest + text).split("\n");
    rest = lines.pop();
    for (const line of lines) {
      const message = JSON.parse(line), asked = waiting.get(message.id);
      waiting.delete(message.id);
      if (message.error) asked?.reject(new Error(message.error.message)); else asked?.resolve(message.result);
    }
  });
  const send = (message) => socket.write(JSON.stringify({ jsonrpc: "2.0", ...message }) + "\n");
  const ask = (method, params) => new Promise((resolve, reject) => {
    if (gone) return reject(gone);
    waiting.set(++next, { resolve, reject });
    send({ id: next, method, params });
  });

  // Lenz removes this folder, pi's own working folder, when it ends pi; a Lenz that quits leaves it to pi.
  process.on("exit", () => {
    try {
      process.chdir(tmpdir());
      rmSync(new URL(import.meta.url), { force: true });
      rmdirSync(new URL(".", import.meta.url));
    } catch {}
  });

  socket.write(token + "\n");
  await ask("initialize", { protocolVersion: "2025-11-25", capabilities: {}, clientInfo: { name: "pi", version: "1" } });
  send({ method: "notifications/initialized" });
  for (const { name, description, inputSchema } of (await ask("tools/list", {})).tools) {
    pi.registerTool({
      name: PREFIX + name, label: name, description, parameters: inputSchema,
      // Lenz answers one call at a time.
      executionMode: "sequential",
      async execute(_id, args) {
        const { content, isError } = await ask("tools/call", { name, arguments: args });
        // Once Lenz has the result, another turn would only say so.
        return { content, details: {}, isError, terminate: name.startsWith("submit_") && !isError };
      },
    });
  }
  // The user's own extensions load too (they bring the models), so a tool one of them turns on is refused here, and
  // Lenz reads what the model really gets: before it asks anything, and again as each run starts.
  pi.on("tool_call", ({ toolName }) => toolName.startsWith(PREFIX) ? undefined : { block: true, reason: "Only Lenz's tools run here" });
  const report = (_event, { model }) => pi.appendEntry("lenz", { tools: pi.getActiveTools(), model: `${model?.provider}/${model?.id}` });
  pi.on("session_start", report);
  pi.on("agent_start", report);
}
