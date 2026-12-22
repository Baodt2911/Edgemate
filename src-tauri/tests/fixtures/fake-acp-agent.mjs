// Minimal ACP agent for tests: newline-delimited JSON-RPC 2.0 over stdio.
// Modes via env: FAKE_CRASH, FAKE_CRASH_ONCE=<marker file>, FAKE_HANG_INIT, FAKE_HANG_PROMPT,
// FAKE_IGNORE_EOF, FAKE_PERM_AFTER_CANCEL, FAKE_AUTH_ERR. FAKE_LOG=<file> records pid/answers.
import { appendFileSync, existsSync, writeFileSync } from "node:fs";
import { createInterface } from "node:readline";

const env = process.env;
const log = (s) => env.FAKE_LOG && appendFileSync(env.FAKE_LOG, s + "\n");
const send = (o) => process.stdout.write(JSON.stringify({ jsonrpc: "2.0", ...o }) + "\n");
// The session updates belong to: "s1" when created, the loaded id after session/load.
let sid = "s1";
const update = (u) => send({ method: "session/update", params: { sessionId: sid, update: u } });
const usage = (used) => update({ sessionUpdate: "usage_update", used, size: 1048576 });
let pendingPrompt = null;
let mergeFirst = null;
let mergeSecond = null;
let steerFirst = null;
let asyncTurns = 0;
log("pid:" + process.pid);

if (env.FAKE_IGNORE_EOF === "1") setInterval(() => {}, 1000);
if (env.FAKE_IGNORE_TERM === "1") process.on("SIGTERM", () => log("ignored SIGTERM"));

const rl = createInterface({ input: process.stdin });
rl.on("line", (line) => {
  if (!line.trim()) return;
  const m = JSON.parse(line);
  if (m.method === "initialize") {
    if (env.FAKE_HANG_INIT === "1") return;
    return send({ id: m.id, result: { protocolVersion: 1, agentCapabilities: { loadSession: env.FAKE_NO_LOAD !== "1", promptCapabilities: { image: env.FAKE_NO_IMAGE !== "1" } }, authMethods: [] } });
  }
  if (m.method === "session/new") {
    if (env.FAKE_AUTH_NEW === "1") return send({ id: m.id, error: { code: -32000, message: "Authentication required" } });
    send({ id: m.id, result: { sessionId: "s1", ...(env.FAKE_TIER ? { _meta: { antigravity: { tier: { name: env.FAKE_TIER, id: "tier-secret-id" } } } } : {}), configOptions: [
      { id: "model", name: "Model", category: "model", type: "select", currentValue: "gemini-4-neon", options: [{ value: "gemini-4-neon", name: "Gemini 4 Neon" }, { value: "claude-opus-5-5", name: "Claude Opus 5.5" }] },
      { id: "thought_level", name: "Thinking Level", category: "thought_level", type: "select", currentValue: "high", options: [{ value: "low", name: "Low" }, { value: "high", name: "High" }] },
    ] } });
    update({ sessionUpdate: "available_commands_update", availableCommands: [{ name: "plan", description: "Plan first" }, { name: "goal", description: "Run until done" }] });
    if (env.FAKE_USAGE === "1") usage(0);
    return;
  }
  if (m.method === "session/load") {
    log("load:" + m.params.sessionId + ":" + m.params.cwd);
    if (env.FAKE_RESUME_FAIL === "1") return send({ id: m.id, error: { code: -32002, message: "Session not found" } });
    sid = m.params.sessionId;
    // The agent replays the old conversation before answering.
    update({ sessionUpdate: "user_message_chunk", content: { type: "text", text: "OLD QUESTION" } });
    update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "OLD ANSWER" } });
    update({ sessionUpdate: "tool_call", toolCallId: "old-t", title: "old", kind: "execute", status: "completed" });
    if (env.FAKE_USAGE_REPLAY === "1") { usage(100); usage(200); usage(300); }
    // Another session's reading while this one loads: it is nobody's context here.
    if (env.FAKE_USAGE_FOREIGN_ON_LOAD === "1") send({ method: "session/update", params: { sessionId: "other", update: { sessionUpdate: "usage_update", used: 999, size: 1048576 } } });
    return setTimeout(() => send({ id: m.id, result: {} }), 50);
  }
  if (m.method === "session/set_config_option") {
    log("config:" + m.params.configId + "=" + m.params.value);
    if (env.FAKE_HANG_CONFIG === "1") return;
    if (env.FAKE_REJECT_CONFIG === "1") return send({ id: m.id, error: { code: -32602, message: "bad value" } });
    if (env.FAKE_SLOW_CONFIG_PERM === "1") {
      setTimeout(() => send({ id: 902, method: "session/request_permission", params: { sessionId: "s1", toolCall: { toolCallId: "t9" },
        options: [{ optionId: "allow", name: "Allow", kind: "allow_once" }] } }), 400);
      return setTimeout(() => send({ id: m.id, result: { configOptions: [] } }), 800);
    }
    return send({ id: m.id, result: { configOptions: [] } });
  }
  if (m.id === 902 && m.result) {
    return log("setup-permission:" + (m.result.outcome?.optionId ?? m.result.outcome?.outcome));
  }
  if (m.method === "session/cancel") {
    log("cancel");
    if (mergeSecond !== null) { send({ id: mergeSecond, result: { stopReason: "cancelled" } }); mergeSecond = null; }
    if (env.FAKE_PERM_AFTER_CANCEL === "1") {
      send({ id: 901, method: "session/request_permission", params: { sessionId: "s1", toolCall: { toolCallId: "t2" },
        options: [{ optionId: "allow", name: "Allow", kind: "allow_once" }] } });
    }
    return;
  }
  // FAKE_PERM_IN_TURN: the turn asks for a permission and ends once it is answered.
  if (m.method === "session/prompt" && env.FAKE_PERM_IN_TURN === "1") {
    pendingPrompt = m.id;
    update({ sessionUpdate: "tool_call", toolCallId: "tp", title: "rm -rf build", kind: "execute", status: "pending" });
    return send({ id: 903, method: "session/request_permission", params: { sessionId: sid, toolCall: { toolCallId: "tp", title: "rm -rf build", kind: "execute" },
      options: [{ optionId: "once", name: "Allow", kind: "allow_once" }, { optionId: "always", name: "Always", kind: "allow_always" }, { optionId: "no", name: "Reject", kind: "reject_once" }] } });
  }
  if (m.id === 903 && (m.result || m.error)) {
    log("turn-permission:" + (m.result?.outcome?.optionId ?? m.result?.outcome?.outcome));
    return send({ id: pendingPrompt, result: { stopReason: "end_turn" } });
  }
  if (m.method === "session/prompt" && env.FAKE_PLAN === "1") {
    update({ sessionUpdate: "plan", entries: [{ content: "Read", priority: "high", status: "completed" }, { content: "Fix", priority: "high", status: "in_progress" }, { content: "Test", priority: "low", status: "pending" }] });
    return send({ id: m.id, result: { stopReason: "end_turn" } });
  }
  if (m.method === "session/prompt" && env.FAKE_ASYNC_TOOL === "1" && asyncTurns++ > 0) {
    // The next prompt is still running when the earlier command ends.
    update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "second" } });
    return setTimeout(() => send({ id: m.id, result: { stopReason: "end_turn" } }), 500);
  }
  if (m.method === "session/prompt" && env.FAKE_ASYNC_TOOL === "1") {
    // As agy with a long command: the prompt ends while the command still runs; it ends later.
    update({ sessionUpdate: "tool_call", toolCallId: "ta", title: "sleep 12", kind: "execute", status: "in_progress" });
    send({ id: m.id, result: { stopReason: "end_turn" } });
    return setTimeout(() => update({ sessionUpdate: "tool_call_update", toolCallId: "ta", status: "completed", content: [{ type: "content", content: { type: "text", text: "FG_DONE" } }] }), 150);
  }
  // FAKE_STEER_THEN_PERM, as agy 1.5.31 (verified live): a second prompt during a turn ends the
  // first at once and carries on; its tool then asks a permission, and after a reject this prompt
  // is never answered — until session/cancel, which ends it as cancelled.
  if (m.method === "session/prompt" && env.FAKE_STEER_THEN_PERM === "1" && mergeFirst !== null) {
    log("steer:" + (m.params.prompt.find((b) => b.type === "text")?.text ?? ""));
    send({ id: mergeFirst, result: { stopReason: "end_turn" } });
    mergeFirst = null;
    mergeSecond = m.id;
    update({ sessionUpdate: "tool_call", toolCallId: "tm", title: "rm -rf build", kind: "execute", status: "pending" });
    return send({ id: 904, method: "session/request_permission", params: { sessionId: sid, toolCall: { toolCallId: "tm", title: "rm -rf build", kind: "execute" },
      options: [{ optionId: "allow", name: "Allow", kind: "allow_once" }, { optionId: "deny", name: "Deny", kind: "reject_once" }] } });
  }
  if (m.method === "session/prompt" && env.FAKE_STEER_THEN_PERM === "1") {
    mergeFirst = m.id;
    log("prompt");
    return update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "thinking " } });
  }
  if (m.id === 904 && m.result) {
    log("merged-permission:" + (m.result.outcome?.optionId ?? m.result.outcome?.outcome));
    if (m.result.outcome?.optionId === "allow") send({ id: mergeSecond, result: { stopReason: "end_turn" } });
    return; // after a reject: nothing more (the agy hang)
  }
  if (m.method === "session/prompt" && env.FAKE_STEER_WAIT === "1" && steerFirst !== null) {
    // A second prompt while one runs is steering (as agy): the first ends, this one continues.
    log("steer:" + (m.params.prompt.find((b) => b.type === "text")?.text ?? ""));
    if (env.FAKE_STEER_REFUSE === "1") {
      send({ id: m.id, error: { code: -32000, message: "no" } });
      return setTimeout(() => send({ id: steerFirst, result: { stopReason: "end_turn" } }), 100);
    }
    send({ id: steerFirst, result: { stopReason: "end_turn" } });
    steerFirst = null;
    if (env.FAKE_NEW_BLOCK) update({ sessionUpdate: "tool_call", toolCallId: "nb", title: "ls", kind: "execute", status: "completed" });
    update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "steered:" + (m.params.prompt.find((b) => b.type === "text")?.text ?? "") } });
    return setTimeout(() => send({ id: m.id, result: { stopReason: "end_turn" } }), 100);
  }
  if (m.method === "session/prompt" && env.FAKE_STEER_WAIT === "1") {
    steerFirst = m.id;
    log("prompt");
    return update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "Hello " } });
  }
  if (m.method === "session/prompt") {
    pendingPrompt = m.id;
    log("blocks:" + JSON.stringify(m.params.prompt.map((b) => b.type === "image" ? b.type + ":" + b.mimeType + ":" + Buffer.from(b.data, "base64").length : b.type)));
    log("prompt");
    log("text:" + (m.params.prompt.find((b) => b.type === "text")?.text ?? ""));
    if (env.FAKE_SESSION_GONE_ONCE && !existsSync(env.FAKE_SESSION_GONE_ONCE)) {
      writeFileSync(env.FAKE_SESSION_GONE_ONCE, "x");
      return send({ id: m.id, error: { code: -32002, message: "Session not found", data: { sessionId: "s1" } } });
    }
    if (env.FAKE_META_ONLY === "1") {
      // Traffic that proves nothing about this prompt: session metadata, another session's text.
      update({ sessionUpdate: "available_commands_update", availableCommands: [] });
      send({ method: "session/update", params: { sessionId: "s-other", update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "elsewhere" } } } });
      return;
    }
    if (env.FAKE_HANG_PROMPT === "1" || env.FAKE_PERM_AFTER_CANCEL === "1") return;
    if (env.FAKE_AUTH_ERR === "1") {
      process.stderr.write("token=SECRET-STDERR-123\n");
      send({ id: m.id, error: { code: -32000, message: "Session expired", data: { token: "SECRET-DATA-456" } } });
      if (env.FAKE_EXIT_AFTER_REPLY === "1") setTimeout(() => process.exit(0), 50);
      if (env.FAKE_EXIT_AFTER_REPLY === "now") process.stdout.write("", () => process.exit(0));
      return;
    }
    update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "Hello " } });
    const crashOnce = env.FAKE_CRASH_ONCE && !existsSync(env.FAKE_CRASH_ONCE);
    if (env.FAKE_CRASH === "1" || crashOnce) {
      if (crashOnce) writeFileSync(env.FAKE_CRASH_ONCE, "x");
      setTimeout(() => process.exit(1), 50);
      return;
    }
    update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "world" } });
    update({ sessionUpdate: "tool_call", toolCallId: "t1", title: "ls", kind: "execute", status: "pending" });
    send({ id: 900, method: "session/request_permission", params: { sessionId: "s1", toolCall: { toolCallId: "t1" },
      options: [{ optionId: "allow", name: "Allow", kind: "allow_once" }, { optionId: "no", name: "No", kind: "reject_once" }] } });
    return;
  }
  if (m.id === 900 && m.result) {
    log("permission:" + (m.result.outcome?.optionId ?? m.result.outcome?.outcome));
    if (env.FAKE_TOOL_SPLIT === "1") {
      // Output first, then a status-only completion; a call that is complete from the start; an edit.
      update({ sessionUpdate: "tool_call_update", toolCallId: "t1", status: "in_progress", content: [{ type: "content", content: { type: "text", text: "SPLIT-OUT" } }] });
      update({ sessionUpdate: "tool_call_update", toolCallId: "t1", status: "completed" });
      update({ sessionUpdate: "tool_call", toolCallId: "t2", title: "date", kind: "execute", status: "completed", rawOutput: "RAW-OUT" });
      update({ sessionUpdate: "tool_call", toolCallId: "t3", title: "Edit the notes", kind: "edit", status: "pending", locations: [{ path: "/tmp/f.md" }] });
      update({ sessionUpdate: "tool_call_update", toolCallId: "t3", status: "completed", content: [{ type: "content", content: { type: "text", text: "FILE BODY" } }] });
      // An edit known only by its diff; an edit with several lines of one file.
      update({ sessionUpdate: "tool_call", toolCallId: "t5", title: "Apply patch", kind: "edit", status: "completed", content: [{ type: "diff", path: "/tmp/d.md", oldText: "a", newText: "b" }] });
      update({ sessionUpdate: "tool_call", toolCallId: "t6", title: "Edit lines", kind: "edit", status: "completed", locations: [{ path: "/tmp/x.md", line: 1 }, { path: "/tmp/x.md", line: 9 }] });
      // Classified late: first "other", then a command with its real title.
      update({ sessionUpdate: "tool_call", toolCallId: "t4", title: "Working", kind: "other", status: "pending" });
      update({ sessionUpdate: "tool_call_update", toolCallId: "t4", kind: "execute", title: "make" });
      update({ sessionUpdate: "tool_call_update", toolCallId: "t4", status: "completed", content: [{ type: "content", content: { type: "text", text: "BUILD-OK" } }] });
    } else {
      update({ sessionUpdate: "tool_call_update", toolCallId: "t1", status: "completed", content: [{ type: "content", content: { type: "text", text: "a\nb" } }] });
    }
    send({ id: pendingPrompt, result: { stopReason: "end_turn" } });
    // Between turns: the agent reports the context as it stands now.
    if (env.FAKE_USAGE === "1") setTimeout(() => usage(5000), 30);
    return;
  }
  if (m.id === 901 && m.result) {
    log("late-permission:" + (m.result.outcome?.optionId ?? m.result.outcome?.outcome));
    return send({ id: pendingPrompt, result: { stopReason: "cancelled" } });
  }
});
if (env.FAKE_IGNORE_EOF !== "1") rl.on("close", () => process.exit(0));
