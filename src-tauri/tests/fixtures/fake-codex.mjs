// Fake `codex app-server` for tests: JSON-RPC lines without "jsonrpc", shaped like a recorded
// real session (initialize, thread/start, turn/start, deltas, item/started, turn/completed).
import readline from "node:readline";
import fs from "node:fs";
const env = process.env;
const log = (s) => env.FAKE_LOG && fs.appendFileSync(env.FAKE_LOG, s + "\n");
const out = (v) => process.stdout.write(JSON.stringify(v) + "\n");
log("pid:" + process.pid);
log("argv:" + JSON.stringify(process.argv.slice(2)));
if (env.FAKE_IGNORE_TERM === "1") process.on("SIGTERM", () => log("ignored SIGTERM"));
if (env.FAKE_HANG_INIT === "1") log("hang-init");

let turnNo = 0;
let current = null; // { id }
const pendingServer = new Map();
const rl = readline.createInterface({ input: process.stdin });
rl.on("close", () => { if (env.FAKE_IGNORE_EOF !== "1") process.exit(0); });

function completeTurn(status, error = null) {
  if (!current) return;
  out({ method: "turn/completed", params: { threadId: "th-1", turn: { id: current.id, items: [], status, error } } });
  current = null;
}

async function runTurn(id) {
  out({ method: "turn/started", params: { threadId: "th-1", turn: { id, status: "inProgress" } } });
  if (env.FAKE_HANG_TURN === "1") return;
  if (env.FAKE_AUTH_ERR === "1") return completeTurn("failed", { message: "unauthorized", codexErrorInfo: "unauthorized", additionalDetails: null });
  out({ method: "item/started", params: { threadId: "th-1", turnId: id, item: { type: "userMessage", id: "u1" } } });
  out({ method: "item/started", params: { threadId: "th-1", turnId: id, item: { type: "agentMessage", id: "a1" } } });
  out({ method: "item/agentMessage/delta", params: { threadId: "th-1", turnId: id, itemId: "a1", delta: "Hello " } });
  if (env.FAKE_CRASH === "1") process.exit(1);
  process.stdout.write("not json at all\n");
  out({ method: "item/agentMessage/delta", params: { threadId: "th-1", turnId: id, itemId: "a1", delta: "world" } });
  out({ method: "item/started", params: { threadId: "th-1", turnId: id, item: { type: "commandExecution", id: "c1", command: "ls", cwd: "/tmp", status: "inProgress", commandActions: [] } } });
  out({ method: "item/started", params: { threadId: "th-1", turnId: id, item: { type: "fileChange", id: "f1", changes: [{ path: "/tmp/notes.md", kind: { type: "update" } }], status: "inProgress" } } });
  if (env.FAKE_APPROVAL === "1") {
    const decision = await new Promise((res) => {
      pendingServer.set("srv-1", res);
      out({ id: "srv-1", method: "item/commandExecution/requestApproval", params: { threadId: "th-1", turnId: id, itemId: "c1", kind: "command", startedAtMs: 0, environmentId: null, command: "rm -rf build" } });
    });
    log("approval:" + JSON.stringify(decision));
  }
  completeTurn("completed");
}

rl.on("line", (line) => {
  const m = JSON.parse(line);
  if (m.id !== undefined && m.method === undefined) {
    const r = pendingServer.get(m.id);
    if (r) { pendingServer.delete(m.id); r(m.result?.decision); }
    return;
  }
  switch (m.method) {
    case "initialize":
      if (env.FAKE_HANG_INIT === "1") return;
      return out({ id: m.id, result: { userAgent: "fake-codex/0.0.0", codexHome: "/tmp", platformFamily: "unix", platformOs: "linux" } });
    case "initialized":
      return;
    case "thread/start":
      log("thread:" + JSON.stringify(m.params));
      return out({ id: m.id, result: { thread: { id: "th-1", model: "gpt-fake", reasoningEffort: "medium" } } });
    case "turn/start": {
      log("prompt");
      log("turn:" + JSON.stringify({ input: m.params.input, model: m.params.model ?? null, effort: m.params.effort ?? null }));
      const id = "tu-" + ++turnNo;
      current = { id };
      out({ id: m.id, result: { turn: { id, items: [], status: "inProgress", error: null } } });
      runTurn(id);
      return;
    }
    case "turn/interrupt":
      log("interrupt:" + m.params.turnId);
      if (env.FAKE_IGNORE_INTERRUPT === "1") return;
      out({ id: m.id, result: {} });
      return completeTurn("interrupted");
    default:
      return out({ id: m.id, error: { code: -32601, message: "unknown method" } });
  }
});
