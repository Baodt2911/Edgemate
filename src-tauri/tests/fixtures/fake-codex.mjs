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
let thread = "th-1"; // the thread opened or resumed
let current = null; // { id }
const pendingServer = new Map();
const rl = readline.createInterface({ input: process.stdin });
rl.on("close", () => { if (env.FAKE_IGNORE_EOF !== "1") process.exit(0); });

function completeTurn(status, error = null) {
  if (!current) return;
  out({ method: "turn/completed", params: { threadId: thread, turn: { id: current.id, items: [], status, error } } });
  current = null;
}

// Context usage: `last` is the latest request, `total` is the thread's running sum (not the context).
const usage = (th, turnId, last, window) => out({ method: "thread/tokenUsage/updated", params: { threadId: th, turnId, tokenUsage: { total: { totalTokens: 90000, inputTokens: 80000, outputTokens: 10000 }, last: { totalTokens: last, inputTokens: last, outputTokens: 0 }, modelContextWindow: window } } });

async function runTurn(id) {
  out({ method: "turn/started", params: { threadId: thread, turn: { id, status: "inProgress" } } });
  if (env.FAKE_HANG_TURN === "1") return;
  if (env.FAKE_AUTH_ERR === "1") return completeTurn("failed", { message: "unauthorized", codexErrorInfo: "unauthorized", additionalDetails: null });
  // FAKE_TURN_ERR: the turn fails with this codexErrorInfo (a JSON value; a bare word is a string).
  if (env.FAKE_TURN_ERR) {
    let info = env.FAKE_TURN_ERR;
    try { info = JSON.parse(info); } catch {}
    return completeTurn("failed", { message: "raw cli text", codexErrorInfo: info, additionalDetails: null });
  }
  // FAKE_RATE_PUSH: a rate-limit push in the turn (no threadId, as the real one).
  if (env.FAKE_RATE_PUSH) out({ method: "account/rateLimits/updated", params: JSON.parse(env.FAKE_RATE_PUSH) });
  out({ method: "item/started", params: { threadId: thread, turnId: id, item: { type: "userMessage", id: "u1" } } });
  out({ method: "item/started", params: { threadId: thread, turnId: id, item: { type: "agentMessage", id: "a1" } } });
  out({ method: "item/agentMessage/delta", params: { threadId: thread, turnId: id, itemId: "a1", delta: "Hello " } });
  if (env.FAKE_PLAN === "1") {
    out({ method: "turn/plan/updated", params: { threadId: thread, turnId: id, explanation: null, plan: [{ step: "Read", status: "completed" }, { step: "Fix", status: "inProgress" }, { step: "Test", status: "pending" }] } });
    out({ method: "item/started", params: { threadId: thread, turnId: id, item: { type: "contextCompaction", id: "cc" } } });
    out({ method: "item/completed", params: { threadId: thread, turnId: id, item: { type: "contextCompaction", id: "cc" } } });
  }
  if (env.FAKE_SUBAGENT === "1") {
    // As recorded: the activity items come on the main thread, the subagent works on its own one.
    const act = (kind, itemId) => ({ type: "subAgentActivity", id: itemId, kind, model: kind === "started" ? "gpt-sub" : null, agentThreadId: "th-sub", agentPath: "/root/count" });
    out({ method: "item/started", params: { threadId: thread, turnId: id, item: act("started", "call_s") } });
    out({ method: "turn/started", params: { threadId: "th-sub", turn: { id: "tu-sub", status: "inProgress" } } });
    out({ method: "item/started", params: { threadId: "th-sub", turnId: "tu-sub", item: { type: "commandExecution", id: "cs", command: "ls | wc -l", status: "inProgress" } } });
    out({ method: "item/agentMessage/delta", params: { threadId: "th-sub", turnId: "tu-sub", itemId: "x", delta: "SUBAGENT TEXT" } });
    out({ method: "turn/completed", params: { threadId: "th-sub", turn: { id: "tu-sub", items: [], status: "completed", error: null } } });
    out({ method: "item/started", params: { threadId: thread, turnId: id, item: act("completed", "subagent-completed-tu-sub") } });
  }
  if (env.FAKE_STEER_WAIT === "1") {
    const text = await new Promise((r) => (current.steer = r));
    out({ method: "item/agentMessage/delta", params: { threadId: thread, turnId: id, itemId: env.FAKE_NEW_BLOCK ? "a2" : "a1", delta: "steered:" + text } });
    return completeTurn("completed");
  }
  if (env.FAKE_CRASH === "1") process.exit(1);
  process.stdout.write("not json at all\n");
  out({ method: "item/agentMessage/delta", params: { threadId: thread, turnId: id, itemId: "a1", delta: "world" } });
  out({ method: "item/started", params: { threadId: thread, turnId: id, item: { type: "commandExecution", id: "c1", command: "ls", cwd: "/tmp", status: "inProgress", commandActions: [] } } });
  out({ method: "item/completed", params: { threadId: thread, turnId: id, item: { type: "commandExecution", id: "c1", command: "ls", cwd: "/tmp", status: "failed", aggregatedOutput: "a\nb", exitCode: 2, commandActions: [] } } });
  out({ method: "item/started", params: { threadId: thread, turnId: id, item: { type: "fileChange", id: "f1", changes: [{ path: "/tmp/notes.md", kind: { type: "update" } }], status: "inProgress" } } });
  out({ method: "item/completed", params: { threadId: thread, turnId: id, item: { type: "fileChange", id: "f1", changes: [{ path: "/tmp/notes.md", kind: { type: "update" } }, { path: "/tmp/b.md", kind: { type: "add" } }], status: "completed" } } });
  if (env.FAKE_COMPACT === "1") out({ method: "item/completed", params: { threadId: thread, turnId: id, item: { type: "contextCompaction", id: "cc1" } } });
  if (env.FAKE_REROUTE === "1") out({ method: "model/rerouted", params: { threadId: thread, turnId: id, fromModel: "gpt-fake", toModel: "gpt-rerouted", reason: "highRiskCyberActivity" } });
  if (env.FAKE_USAGE_OTHER === "1") usage("th-other", id, 111, 222);
  if (env.FAKE_USAGE === "1") usage(thread, id, 4200, env.FAKE_USAGE_NULL === "1" ? null : 258400);
  if (env.FAKE_PERMISSIONS === "1") {
    const r = await new Promise((res) => {
      pendingServer.set("srv-p", res);
      out({ id: "srv-p", method: "item/permissions/requestApproval", params: { threadId: thread, turnId: id, itemId: "p1", environmentId: null, startedAtMs: 0, cwd: "/tmp", reason: null, permissions: { network: { enabled: true }, fileSystem: null } } });
    });
    log("permissions:" + JSON.stringify(r));
  }
  if (env.FAKE_APPROVAL === "1") {
    const decision = await new Promise((res) => {
      pendingServer.set("srv-1", res);
      out({ id: "srv-1", method: "item/commandExecution/requestApproval", params: { threadId: thread, turnId: id, itemId: "c1", kind: "command", startedAtMs: 0, environmentId: null, command: "rm -rf build" } });
    });
    log("approval:" + JSON.stringify(decision));
  }
  completeTurn("completed");
}

rl.on("line", (line) => {
  const m = JSON.parse(line);
  if (m.id !== undefined && m.method === undefined) {
    const r = pendingServer.get(m.id);
    if (r) { pendingServer.delete(m.id); r(m.id === "srv-p" ? (m.result ?? m.error) : m.result?.decision); }
    return;
  }
  switch (m.method) {
    case "initialize":
      if (env.FAKE_HANG_INIT === "1") return;
      if (env.FAKE_INIT_DELAY) return setTimeout(() => out({ id: m.id, result: { userAgent: "fake-codex/0.0.0" } }), Number(env.FAKE_INIT_DELAY));
      return out({ id: m.id, result: { userAgent: "fake-codex/0.0.0", codexHome: "/tmp", platformFamily: "unix", platformOs: "linux" } });
    case "initialized":
      return;
    case "thread/start":
      log("thread:" + JSON.stringify(m.params));
      if (env.FAKE_RATE_PUSH_ON_START) out({ method: "account/rateLimits/updated", params: JSON.parse(env.FAKE_RATE_PUSH_ON_START) });
      out({ id: m.id, result: { thread: { id: "th-1", model: "gpt-fake", reasoningEffort: "medium" } } });
      // Between turns: the server reports the usage the thread starts with.
      if (env.FAKE_USAGE_IDLE === "1") usage("th-1", "tu-0", 1500, 258400);
      if (env.FAKE_RATE_PUSH_IDLE) out({ method: "account/rateLimits/updated", params: JSON.parse(env.FAKE_RATE_PUSH_IDLE) });
      if (env.FAKE_STOP_READING === "1") { log("stopped-reading"); rl.pause(); process.stdin.pause(); setInterval(() => {}, 1000); }
      return;
    case "thread/resume":
      log("resume:" + JSON.stringify(m.params));
      if (env.FAKE_RESUME_FAIL === "1") return out({ id: m.id, error: { code: -32600, message: "no rollout found for thread id" } });
      thread = m.params.threadId;
      // The history is replayed before the answer: usage notifications come first.
      if (env.FAKE_USAGE_ON_RESUME === "1") usage(thread, "tu-0", 7000, 258400);
      return out({ id: m.id, result: { thread: { id: thread, model: "gpt-fake", reasoningEffort: "medium" } } });
    case "turn/start": {
      if (m.params.approvalPolicy || m.params.sandboxPolicy) log("turn-perm:" + JSON.stringify({ a: m.params.approvalPolicy ?? null, s: m.params.sandboxPolicy?.type ?? null, r: m.params.approvalsReviewer ?? null }));
      if (env.FAKE_TURN_START_ERR === "1") return out({ id: m.id, error: { code: -32600, message: "refused" } });
      log("prompt");
      log("turn:" + JSON.stringify({ input: m.params.input, model: m.params.model ?? null, effort: m.params.effort ?? null }));
      const id = "tu-" + ++turnNo;
      if (env.FAKE_FOREIGN === "1") {
        // Events of another thread and of an unknown turn, before our start reply.
        out({ method: "turn/started", params: { threadId: "th-other", turn: { id: "tu-x", status: "inProgress" } } });
        out({ method: "turn/completed", params: { threadId: "th-other", turn: { id: "tu-x", items: [], status: "completed", error: null } } });
        out({ method: "item/agentMessage/delta", params: { threadId: "th-other", turnId: "tu-x", itemId: "z", delta: "FOREIGN" } });
        pendingServer.set("srv-f", (d) => log("foreign-approval:" + JSON.stringify(d)));
        out({ id: "srv-f", method: "item/commandExecution/requestApproval", params: { threadId: "th-other", turnId: "tu-x", itemId: "c", kind: "command", startedAtMs: 0, environmentId: null } });
      }
      if (env.FAKE_LATE_EVENTS === "1" && turnNo > 1) {
        const old = "tu-" + (turnNo - 1);
        out({ method: "item/agentMessage/delta", params: { threadId: thread, turnId: old, itemId: "x", delta: "LATE" } });
        out({ method: "turn/completed", params: { threadId: thread, turn: { id: old, items: [], status: "completed", error: null } } });
      }
      current = { id };
      out({ id: m.id, result: { turn: { id, items: [], status: "inProgress", error: null } } });
      runTurn(id);
      return;
    }
    case "turn/steer": {
      log("steer:" + JSON.stringify(m.params));
      // As the real server: only into the active turn whose id the client names.
      if (!current || m.params.expectedTurnId !== current.id || m.params.threadId !== thread) return out({ id: m.id, error: { code: -32600, message: "expected active turn id" } });
      out({ id: m.id, result: { turnId: current.id } });
      const text = m.params.input.map((i) => i.text ?? "").join("");
      if (current.steer) { const r = current.steer; current.steer = null; r(text); }
      return;
    }
    case "thread/compact/start": {
      // As recorded on codex 0.179.0: an empty reply, then the compaction runs as a turn.
      log("compact:" + JSON.stringify(m.params));
      if (m.params.threadId !== thread) return out({ id: m.id, error: { code: -32600, message: "thread not found" } });
      const id = "tu-" + ++turnNo;
      current = { id };
      out({ id: m.id, result: {} });
      const run = () => {
      out({ method: "turn/started", params: { threadId: thread, turn: { id, status: "inProgress" } } });
      out({ method: "item/started", params: { threadId: thread, turnId: id, item: { type: "contextCompaction", id: "cc" } } });
      if (env.FAKE_HANG_TURN === "1") return;
      if (env.FAKE_TURN_ERR) return completeTurn("failed", { message: "raw cli text", codexErrorInfo: env.FAKE_TURN_ERR, additionalDetails: null });
      out({ method: "item/completed", params: { threadId: thread, turnId: id, item: { type: "contextCompaction", id: "cc" } } });
      completeTurn("completed");
      };
      // FAKE_COMPACT_LATE_START: the turn is named this long after the reply.
      if (env.FAKE_COMPACT_LATE_START) return void setTimeout(run, Number(env.FAKE_COMPACT_LATE_START));
      return run();
    }
    case "turn/interrupt":
      log("interrupt:" + m.params.turnId);
      if (env.FAKE_APPROVAL_AFTER_STOP === "1") {
        pendingServer.set("srv-2", (d) => { log("late-approval:" + JSON.stringify(d)); out({ id: m.id, result: {} }); completeTurn("interrupted"); });
        out({ id: "srv-2", method: "item/fileChange/requestApproval", params: { threadId: thread, turnId: m.params.turnId, itemId: "f9", startedAtMs: 0 } });
        return;
      }
      if (env.FAKE_IGNORE_INTERRUPT === "1") return;
      out({ id: m.id, result: {} });
      return completeTurn("interrupted");
    case "model/list":
      return out({ id: m.id, result: { nextCursor: null, data: [
        { id: "gpt-a", displayName: "GPT-A", hidden: false, isDefault: false, supportedReasoningEfforts: [{ reasoningEffort: "low", description: "" }, { reasoningEffort: "max", description: "" }], defaultReasoningEffort: "low", inputModalities: ["text", "image"] },
        { id: "gpt-b", displayName: "GPT-B", hidden: false, isDefault: true, supportedReasoningEfforts: [{ reasoningEffort: "medium", description: "" }], defaultReasoningEffort: "medium", inputModalities: ["text"] },
        { id: "gpt-hidden", displayName: "Hidden", hidden: true, isDefault: false, supportedReasoningEfforts: [], defaultReasoningEffort: "low", inputModalities: ["text"] },
      ] } });
    case "skills/list":
      log("skills-cwds:" + JSON.stringify(m.params.cwds));
      return out({ id: m.id, result: { data: [{ cwd: m.params.cwds[0], skills: [
        { name: "deploy", description: "Ship it", path: "/s/deploy/SKILL.md", scope: "user", enabled: true, pluginId: null },
        { name: "off", description: "Disabled", path: "/s/off/SKILL.md", scope: "user", enabled: false, pluginId: null },
      ] }] } });
    case "account/login/start":
      log("login-start:" + JSON.stringify(m.params));
      out({ id: m.id, result: { type: "chatgpt", loginId: "login-1", authUrl: env.FAKE_AUTH_URL ?? "https://auth.example/oauth?state=secret-state" } });
      // FAKE_LOGIN_DONE_MS: the browser step finishes after this long (FAKE_LOGIN_OK=0: it fails).
      if (env.FAKE_LOGIN_DONE_MS) setTimeout(() => {
        const ok = env.FAKE_LOGIN_OK !== "0";
        if (ok && env.FAKE_STATE) fs.writeFileSync(env.FAKE_STATE, "in");
        out({ method: "account/login/completed", params: { loginId: "login-1", success: ok, error: ok ? null : "denied" } });
      }, Number(env.FAKE_LOGIN_DONE_MS));
      return;
    case "account/login/cancel":
      log("login-cancel:" + JSON.stringify(m.params));
      return out({ id: m.id, result: { status: "canceled" } });
    case "account/logout":
      log("logout:" + JSON.stringify(m.params));
      if (env.FAKE_STATE) fs.writeFileSync(env.FAKE_STATE, "out");
      return out({ id: m.id, result: {} });
    case "account/read": {
      const st = env.FAKE_STATE && fs.existsSync(env.FAKE_STATE) ? fs.readFileSync(env.FAKE_STATE, "utf8").trim() : null;
      if (st === "out") return out({ id: m.id, result: { account: null, requiresOpenaiAuth: true } });
      if (st === "in") return out({ id: m.id, result: { account: { type: "chatgpt", email: "someone@example.com", planType: "pro" }, requiresOpenaiAuth: true } });
    }
    // falls through
    case "account/read:env":
      return out({ id: m.id, result: env.FAKE_SIGNED_OUT === "1" ? { account: null, requiresOpenaiAuth: true } : { account: { type: env.FAKE_ACCOUNT_TYPE || "chatgpt", email: "someone@example.com", planType: "pro" }, requiresOpenaiAuth: true } });
    case "account/rateLimits/read":
      log("rate-limits-read:" + JSON.stringify(m.params));
      if (env.FAKE_RATE_READ_ERR === "1") return out({ id: m.id, error: { code: -32600, message: "not available" } });
      return out({ id: m.id, result: env.FAKE_RATE_LIMITS ? JSON.parse(env.FAKE_RATE_LIMITS) : { rateLimits: { limitId: "codex", primary: { usedPercent: 42, windowDurationMins: 300, resetsAt: 4102444800 }, planType: "pro" }, rateLimitsByLimitId: null } });
    default:
      return out({ id: m.id, error: { code: -32601, message: "unknown method" } });
  }
});
