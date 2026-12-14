// Minimal ACP agent for tests: newline-delimited JSON-RPC 2.0 over stdio.
import { appendFileSync } from "node:fs";
import { createInterface } from "node:readline";

const log = (s) => process.env.FAKE_LOG && appendFileSync(process.env.FAKE_LOG, s + "\n");
const send = (o) => process.stdout.write(JSON.stringify({ jsonrpc: "2.0", ...o }) + "\n");
const update = (u) => send({ method: "session/update", params: { sessionId: "s1", update: u } });
let pendingPrompt = null;

createInterface({ input: process.stdin }).on("line", (line) => {
  if (!line.trim()) return;
  const m = JSON.parse(line);
  if (m.method === "initialize" && process.env.FAKE_HANG_INIT === "1") { log("pid:" + process.pid); return; }
  if (m.method === "initialize") return send({ id: m.id, result: { protocolVersion: 1, agentCapabilities: {}, authMethods: [] } });
  if (m.method === "session/new") return send({ id: m.id, result: { sessionId: "s1" } });
  if (m.method === "session/prompt" && process.env.FAKE_HANG_PROMPT === "1") { log("pid:" + process.pid); return; }
  if (m.method === "session/prompt") {
    pendingPrompt = m.id;
    update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "Hello " } });
    if (process.env.FAKE_CRASH === "1") setTimeout(() => process.exit(1), 50);
    else {
      update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "world" } });
      update({ sessionUpdate: "tool_call", toolCallId: "t1", title: "ls", kind: "execute", status: "pending" });
      send({ id: 900, method: "session/request_permission", params: { sessionId: "s1", toolCall: { toolCallId: "t1" },
        options: [{ optionId: "allow", name: "Allow", kind: "allow_once" }, { optionId: "no", name: "No", kind: "reject_once" }] } });
    }
    return;
  }
  if (m.id === 900 && m.result) {
    log("permission:" + (m.result.outcome?.optionId ?? m.result.outcome?.outcome));
    return send({ id: pendingPrompt, result: { stopReason: "end_turn" } });
  }
});
