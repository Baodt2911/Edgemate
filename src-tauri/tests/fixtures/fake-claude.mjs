// Fake `claude -p --input-format stream-json --output-format stream-json` for tests, shaped like
// a recorded real session (control initialize, stream_event deltas, assistant tool_use, result).
import readline from "node:readline";
import fs from "node:fs";
const env = process.env;
const log = (s) => env.FAKE_LOG && fs.appendFileSync(env.FAKE_LOG, s + "\n");
const out = (v) => process.stdout.write(JSON.stringify(v) + "\n");
log("pid:" + process.pid);
log("argv:" + JSON.stringify(process.argv.slice(2)));
if (env.FAKE_IGNORE_TERM === "1") process.on("SIGTERM", () => log("ignored SIGTERM"));
if (env.FAKE_RESUME_FAIL === "1" && process.argv.includes("--resume")) {
  process.stderr.write("No conversation found with session ID\n");
  process.exit(1);
}

const ok = (id, response = {}) => out({ type: "control_response", response: { subtype: "success", request_id: id, response } });
let busy = false;
let turns = 0;
let lateCtx = null;
let steerWait = null;
const pending = new Map();
const rl = readline.createInterface({ input: process.stdin });
rl.on("close", () => { if (env.FAKE_IGNORE_EOF !== "1") process.exit(0); });

const result = (extra) => { busy = false; out({ type: "result", session_id: "s-1", ...extra }); };
const delta = (text) => out({ type: "stream_event", event: { type: "content_block_delta", index: 0, delta: { type: "text_delta", text } } });

async function turn() {
  busy = true;
  turns++;
  out({ type: "system", subtype: "init", session_id: "s-" + turns, model: "claude-fake" });
  if (env.FAKE_HANG_TURN === "1") return;
  if (env.FAKE_COMPACT === "1") out({ type: "system", subtype: "compact_boundary", compact_metadata: { trigger: "auto" } });
  if (env.FAKE_AUTH_ERR === "1") {
    out({ type: "assistant", error: "authentication_failed", message: { content: [{ type: "text", text: "Please run /login" }] } });
    return result({ subtype: "success", is_error: true, api_error_status: 401, result: "Please run /login" });
  }
  if (env.FAKE_RESULT_ERR) {
    const rate = (extra) => out({ type: "rate_limit_event", rate_limit_info: { status: "rejected", rateLimitType: "five_hour", utilization: 1, resetsAt: 4102444800, ...extra }, session_id: "s-1" });
    switch (env.FAKE_RESULT_ERR) {
      case "assistant":
        out({ type: "assistant", error: "rate_limit", message: { content: [{ type: "text", text: "limit reached" }] } });
        return result({ subtype: "success", is_error: true, result: "limit reached" });
      case "429":
        return result({ subtype: "success", is_error: true, api_error_status: 429, result: "too many" });
      case "rejected_event":
        rate({});
        return result({ subtype: "success", is_error: true, result: "nope" });
      case "allowed_event": // an event that is not a rejection must not turn an error into a quota error
        rate({ status: "allowed" });
        return result({ subtype: "success", is_error: true, result: "boom" });
      default:
        return result({ subtype: "success", is_error: true, api_error_status: 500, result: "boom" });
    }
  }
  if (env.FAKE_REUSE_EDIT_ID === "1" && turns > 1) {
    // A later turn reuses an earlier edit's call id for a command.
    out({ type: "assistant", message: { content: [{ type: "tool_use", id: "t2", name: "Bash", input: { command: "pwd" } }] } });
    out({ type: "user", message: { role: "user", content: [{ type: "tool_result", tool_use_id: "t2", content: "/w" }] } });
    return result({ subtype: "success", is_error: false, stop_reason: "end_turn", result: "" });
  }
  delta("Hello ");
  if (env.FAKE_TASKS === "1") {
    // Shaped like a recorded session: a subagent inside the turn, a foreground command (not shown),
    // and a background command that ends after the result.
    const sys = (o) => out({ type: "system", ...o, session_id: "s-1" });
    sys({ subtype: "task_started", task_id: "a1", tool_use_id: "tu1", description: "Count files", subagent_type: "general-purpose", is_backgrounded: false, task_type: "local_agent", prompt: "run ls" });
    // The subagent's own call and its result carry the Agent call as parent.
    out({ type: "assistant", parent_tool_use_id: "tu1", message: { content: [{ type: "tool_use", id: "child1", name: "Bash", input: { command: "ls | wc -l" } }, { type: "tool_use", id: "child2", name: "TodoWrite", input: { todos: [{ content: "child plan", status: "pending" }] } }] } });
    out({ type: "user", parent_tool_use_id: "tu1", message: { role: "user", content: [{ type: "tool_result", tool_use_id: "child1", content: "0" }] } });
    sys({ subtype: "task_progress", task_id: "a1", tool_use_id: "tu1", description: "Running Count files", subagent_type: "general-purpose", last_tool_name: "Bash", usage: { total_tokens: 10, tool_uses: 1, duration_ms: 5 } });
    sys({ subtype: "task_updated", task_id: "a1", patch: { status: "completed", end_time: 1 } });
    sys({ subtype: "task_notification", task_id: "a1", tool_use_id: "tu1", status: "completed", output_file: "/tmp/x", summary: "There are 0 files" });
    sys({ subtype: "task_started", task_id: "f1", tool_use_id: "tu2", description: "Sleep 8", is_backgrounded: false, task_type: "local_bash" });
    sys({ subtype: "task_notification", task_id: "f1", tool_use_id: "tu2", status: "completed", summary: "Sleep 8" });
    sys({ subtype: "task_started", task_id: "b1", tool_use_id: "tu3", description: "Sleep 25 then echo", is_backgrounded: true, task_type: "local_bash" });
    result({ subtype: "success", is_error: false, stop_reason: "end_turn", result: "" });
    setTimeout(() => {
      sys({ subtype: "task_updated", task_id: "b1", patch: { status: "completed", end_time: 2 } });
      sys({ subtype: "task_notification", task_id: "b1", tool_use_id: "tu3", status: "completed", summary: "Sleep 25 then echo" });
      if (env.FAKE_AUTO_TURN === "1") {
        // The finished task starts a turn by itself, with no message from the client.
        sys({ subtype: "session_state_changed", state: "running" });
        sys({ subtype: "init", model: "claude-fake" });
        delta("BG done");
        out({ type: "result", session_id: "s-1", subtype: "success", is_error: false, stop_reason: "end_turn", result: "BG done" });
        sys({ subtype: "session_state_changed", state: "idle" });
      }
    }, 100);
    return;
  }
  if (env.FAKE_STEER_WAIT === "1") {
    // A message written while the turn runs is read inside it (as the real CLI does).
    const text = await new Promise((r) => (steerWait = r));
    if (env.FAKE_NEW_BLOCK) out({ type: "stream_event", event: { type: "content_block_start", index: 0, content_block: { type: "text", text: "" } } });
    delta("steered:" + text);
    return result({ subtype: "success", is_error: false, stop_reason: "end_turn", result: "" });
  }
  if (env.FAKE_CRASH === "1") process.exit(1);
  process.stdout.write("not json at all\n");
  delta("world");
  out({ type: "assistant", message: { content: [
    { type: "tool_use", id: "t1", name: "Bash", input: { command: "ls" } },
    { type: "tool_use", id: "t2", name: "Edit", input: { file_path: "/tmp/notes.md" } },
    { type: "tool_use", id: "t3", name: "WebFetch", input: { url: "https://example.com" } },
  ] } });
  out({ type: "user", message: { role: "user", content: [
    { type: "tool_result", tool_use_id: "t1", content: "a\nb", is_error: true },
    { type: "tool_result", tool_use_id: "t2", content: [{ type: "text", text: "edited" }] },
  ] } });
  if (env.FAKE_ASK_PERMISSION === "1") {
    if (env.FAKE_CRASH_ON_PERMISSION === "1") setTimeout(() => process.exit(3), 300);
    if (env.FAKE_PERM_DELAY) await new Promise((r) => setTimeout(r, Number(env.FAKE_PERM_DELAY)));
    const r = await new Promise((res) => {
      pending.set("perm-1", res);
      out({ type: "control_request", request_id: "perm-1", request: { subtype: "can_use_tool", tool_name: "Bash", input: { command: "rm -rf build" },
        ...(env.FAKE_SUGGEST === "1" ? { permission_suggestions: [{ type: "addRules", rules: [{ toolName: "Bash", ruleContent: "rm:*" }], behavior: "allow", destination: "session" }] } : {}) } });
    });
    log("permission:" + r?.behavior + (r?.updatedPermissions ? ":rules=" + r.updatedPermissions.length : ""));
  }
  // FAKE_RATE_EVENT: a rate_limit_event (the JSON given) in the turn, then again after it ended.
  if (env.FAKE_RATE_EVENT) out({ type: "rate_limit_event", rate_limit_info: JSON.parse(env.FAKE_RATE_EVENT), session_id: "s-1" });
  result({ subtype: "success", is_error: false, stop_reason: "end_turn", result: "Hello world" });
  // Status traffic after the answer with no background task behind it: no turn of its own.
  if (env.FAKE_STRAY_STATE === "1") setTimeout(() => { out({ type: "system", subtype: "session_state_changed", state: "running" }); out({ type: "system", subtype: "init", session_id: "s-1" }); }, 50);
  if (env.FAKE_RATE_EVENT && env.FAKE_RATE_IDLE === "1") out({ type: "rate_limit_event", rate_limit_info: { ...JSON.parse(env.FAKE_RATE_EVENT), rateLimitType: "seven_day" } });
}

rl.on("line", (line) => {
  const m = JSON.parse(line);
  if (m.type === "control_response") {
    const r = pending.get(m.response?.request_id);
    if (r) { pending.delete(m.response.request_id); r(m.response.response); }
    return;
  }
  if (m.type === "control_request") {
    const q = m.request;
    switch (q.subtype) {
      case "initialize":
        if (env.FAKE_HANG_INIT === "1") return;
        if (env.FAKE_INIT_ERR === "1") return out({ type: "control_response", response: { subtype: "error", request_id: m.request_id, error: "boom" } });
        if (env.FAKE_STOP_READING === "1") setTimeout(() => { log("stopped-reading"); rl.pause(); process.stdin.pause(); setInterval(() => {}, 1000); }, 0);
        return ok(m.request_id, {
          commands: [{ name: "review", description: "Review code", argumentHint: "" }],
          models: [
            { value: "default", displayName: "Default (recommended)", supportedEffortLevels: ["low", "medium", "high"] },
            { value: "sonnet", displayName: "Sonnet 5.5", supportedEffortLevels: ["low", "high"] },
            { value: "claude-old", displayName: "Old", overflow: true, supportedEffortLevels: ["low"] },
          ],
          account: env.FAKE_SIGNED_OUT === "1" ? null : { email: "someone@example.com" },
        });
      case "interrupt":
        log("interrupt");
        if (env.FAKE_ASK_PERMISSION_ON_INTERRUPT === "1") {
          pending.set("perm-9", (r) => { log("late-permission:" + r?.behavior); ok(m.request_id, {}); result({ subtype: "error_during_execution", is_error: true }); });
          return out({ type: "control_request", request_id: "perm-9", request: { subtype: "can_use_tool", tool_name: "Bash", input: { command: "ls" } } });
        }
        if (env.FAKE_IGNORE_INTERRUPT === "1") return;
        if (env.FAKE_INTERRUPT_ACK_ONLY === "1") { log("ack-only"); return ok(m.request_id, { still_queued: [] }); }
        ok(m.request_id, { still_queued: [] });
        if (busy) result({ subtype: "error_during_execution", is_error: true, stop_reason: null });
        return;
      case "set_permission_mode":
        log("set_permission_mode:" + q.mode);
        if (env.FAKE_REJECT_MODE === "1") return out({ type: "control_response", response: { subtype: "error", request_id: m.request_id, error: "bypass_not_launched" } });
        return ok(m.request_id, { mode: q.mode });
      case "set_model":
        log("set_model:" + q.model);
        if (env.FAKE_REJECT_MODEL === "1") return out({ type: "control_response", response: { subtype: "error", request_id: m.request_id, error: "not_found" } });
        if (env.FAKE_SLOW_CONTROL === "1") return setTimeout(() => ok(m.request_id, { model: q.model }), 600);
        return ok(m.request_id, { model: q.model });
      case "get_context_usage":
        log("ctx-request:" + m.request_id + ":" + q.detail);
        if (env.FAKE_CTX_HANG === "1") { lateCtx = m.request_id; return; }
        return ok(m.request_id, { totalTokens: 1200, maxTokens: 200000, autoCompactThreshold: 160000, isAutoCompactEnabled: env.FAKE_CTX_NO_AUTO === "1" ? false : true });
      case "apply_flag_settings":
        log("effort:" + q.settings?.effortLevel);
        return ok(m.request_id);
      default:
        return out({ type: "control_response", response: { subtype: "error", request_id: m.request_id, error: "unsupported" } });
    }
  }
  if (m.type === "user") {
    if (env.FAKE_SYSTEM_ONLY === "1") {
      // Status traffic only: nothing shows this message was answered.
      out({ type: "system", subtype: "status", status: "idle" });
      log("status-only");
      return;
    }
    if (busy && steerWait) {
      const r = steerWait;
      steerWait = null;
      log("steer");
      return r(m.message.content.map((c) => c.text ?? "").join(""));
    }
    log("prompt");
    // A context answer that came too late: it arrives with the next message.
    if (lateCtx) { ok(lateCtx, { totalTokens: 999, maxTokens: 1000, autoCompactThreshold: 900, isAutoCompactEnabled: true }); lateCtx = null; }
    log("content:" + JSON.stringify(m.message.content.map((c) => c.type === "image" ? { type: "image", media_type: c.source.media_type, bytes: Buffer.from(c.source.data, "base64").length } : { type: c.type, text: c.text })));
    turn();
  }
});
