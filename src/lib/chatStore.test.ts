import { expect, test, describe, it } from "vitest";
import { applyEvent, canChangeFolder, canStartNewChat, createChat, revertLastTurn, userMessage, chatFromStored, steerMessage } from "./chatStore";
import { summarizeActivity } from "./activity";

const d = (text: string) => ({ type: "text_delta", conv_id: "c1", text }) as const;

test("deltas append to the current assistant message", () => {
  let s = userMessage(createChat("c1"), "hi");
  s = applyEvent(s, d("Hello "));
  s = applyEvent(s, d("world"));
  expect(s.messages.map((m) => [m.role, m.text])).toEqual([["user", "hi"], ["assistant", "Hello world"]]);
  expect(s.running).toBe(true);
});

test("turn end stops running", () => {
  let s = userMessage(createChat("c1"), "hi");
  s = applyEvent(s, { type: "turn_end", conv_id: "c1", stop_reason: "end_turn" });
  expect(s.running).toBe(false);
});

test("error keeps partial text and records code and hint", () => {
  let s = userMessage(createChat("c1"), "hi");
  s = applyEvent(s, d("Hel"));
  s = applyEvent(s, { type: "error", conv_id: "c1", code: "auth_required", hint: "agy acp --login" });
  expect(s.messages.at(-1)?.text).toBe("Hel");
  expect(s.error).toEqual({ code: "auth_required", hint: "agy acp --login" });
  expect(s.running).toBe(false);
});

test("tool events counted on the message", () => {
  let s = userMessage(createChat("c1"), "hi");
  s = applyEvent(s, { type: "tool", conv_id: "c1", kind: "command", title: "ls" });
  s = applyEvent(s, { type: "tool", conv_id: "c1", kind: "command", title: "pwd" });
  expect(summarizeActivity(s.messages.at(-1)!.tools)).toEqual({ commands: 2, files: 0, others: 0 });
});

test("events for another conversation are ignored", () => {
  const s = userMessage(createChat("c1"), "hi");
  expect(applyEvent(s, { type: "text_delta", conv_id: "other", text: "x" })).toBe(s);
});

test("folder can only change before the first message", () => {
  const s = createChat("c1");
  expect(canChangeFolder(s)).toBe(true);
  expect(canChangeFolder(userMessage(s, "hi"))).toBe(false);
});

test("context lost notice appears at the turn it happened", () => {
  let s = userMessage(createChat("c1"), "first");
  s = applyEvent(s, { type: "turn_end", conv_id: "c1", stop_reason: "end_turn" });
  s = userMessage(s, "again");
  s = applyEvent(s, { type: "notice", conv_id: "c1", code: "context_lost" });
  expect(s.messages.map((m) => m.role)).toEqual(["user", "assistant", "user", "notice", "assistant"]);
});

test("new chat is blocked while a turn runs", () => {
  const s = userMessage(createChat("c1"), "hi");
  expect(canStartNewChat(s)).toBe(false);
  expect(canStartNewChat(applyEvent(s, { type: "turn_end", conv_id: "c1", stop_reason: "end_turn" }))).toBe(true);
});

test("a rejected send is taken back without touching earlier turns", () => {
  let s = userMessage(createChat("c1"), "first");
  s = applyEvent(s, { type: "turn_end", conv_id: "c1", stop_reason: "end_turn" });
  const before = s;
  s = revertLastTurn(userMessage(s, "second"));
  expect(s.messages).toEqual(before.messages);
  expect(s.running).toBe(false);
});

test("a user message keeps its images in order", () => {
  const s = userMessage(createChat("c"), "a [Image #1] b [Image #2]", ["u1", "u2"]);
  expect(s.messages[0].images).toEqual(["u1", "u2"]);
});

test("a refused turn can keep the user's text when it cannot go back to the composer", () => {
  const s = revertLastTurn(userMessage(createChat("c1"), "hi"), true);
  expect(s.messages.map((m) => [m.role, m.text])).toEqual([["user", "hi"]]);
  expect(s.running).toBe(false);
});

test("a stored conversation becomes the chat state", () => {
  const s = chatFromStored({
    id: "c9",
    folder: "/w",
    running: false,
    choice: { agent: "claude", model: "opus", effort: null },
    messages: [
      { seq: 1, role: "user", text: "look", agent: null, model: null, status: "done", images: ["/d/a.png"], tools: [] },
      { seq: 2, role: "assistant", text: "partial", agent: "codex", model: "gpt", status: "interrupted", images: [], tools: [{ kind: "command", title: "make", output: "", cut: false, exit_code: null, ok: null }] },
      { seq: 3, role: "notice", text: "switched:claude", agent: "claude", model: null, status: "done", images: [], tools: [] },
    ],
  });
  expect(s.convId).toBe("c9");
  expect(s.running).toBe(false);
  expect(s.messages[0]).toMatchObject({ role: "user", text: "look", imagePaths: ["/d/a.png"], images: [] });
  expect(s.messages[1]).toMatchObject({ role: "assistant", text: "partial", agent: "codex", model: "gpt", status: "interrupted" });
  expect(s.messages[1].tools).toMatchObject([{ kind: "command", title: "make" }]);
  expect(s.messages[2]).toMatchObject({ role: "notice", text: "switched:claude" });
});

test("the answer of a new turn carries the agent and model that give it", () => {
  const s = userMessage(createChat("c1"), "hi", [], { agent: "codex", model: "gpt" });
  expect(s.messages[1]).toMatchObject({ role: "assistant", agent: "codex", model: "gpt" });
});

import { collapseSwitchNotices, type Msg } from "./chatStore";
describe("collapseSwitchNotices", () => {
  const user = (): Msg => ({ role: "user", text: "q", tools: [] });
  const ai = (agent: Msg["agent"]): Msg => ({ role: "assistant", text: "a", tools: [], agent });
  const sw = (agent: string): Msg => ({ role: "notice", text: "switched:" + agent, tools: [] });
  const shown = (list: Msg[]) => collapseSwitchNotices(list).map((x) => x.m.text.startsWith("switched:") ? x.m.text : x.m.role);
  it("keeps only the last of several switches made in a row", () => {
    expect(shown([user(), ai("codex"), sw("claude"), sw("agy"), sw("claude"), user(), ai("claude")])).toEqual(["user", "assistant", "switched:claude", "user", "assistant"]);
  });
  it("hides a switch never sent to, or one the next answer did not come from (older chats)", () => {
    expect(shown([user(), ai("codex"), sw("claude")])).toEqual(["user", "assistant"]);
    expect(shown([user(), ai("claude"), sw("codex"), user(), ai("claude")])).toEqual(["user", "assistant", "user", "assistant"]);
  });
  it("shows nothing when the switches end where they began", () => {
    expect(shown([user(), ai("codex"), sw("claude"), sw("agy"), sw("codex")])).toEqual(["user", "assistant"]);
  });
  it("keeps a switch followed by that agent's answer", () => {
    expect(shown([user(), ai("codex"), sw("claude"), user(), ai("claude"), sw("agy"), user(), ai("agy")])).toEqual(["user", "assistant", "switched:claude", "user", "assistant", "switched:agy", "user", "assistant"]);
  });
  it("leaves other notices alone and keeps each message's own index", () => {
    const list: Msg[] = [user(), ai("codex"), { role: "notice", text: "context_moved", tools: [] }, sw("claude"), sw("agy"), user(), ai("agy")];
    const out = collapseSwitchNotices(list);
    expect(out.map((x) => x.i)).toEqual([0, 1, 2, 4, 5, 6]);
  });
});

describe("how long a turn ran", () => {
  const end = { type: "turn_end", conv_id: "c1", stop_reason: "end_turn" } as const;
  it("starts counting when the question is sent and stops at the turn's end", () => {
    let s = userMessage(createChat("c1"), "hi", [], null, 1000);
    expect(s.messages.at(-1)?.startedAt).toBe(1000);
    expect(s.messages.at(-1)?.elapsedMs).toBeUndefined();
    s = applyEvent(s, end, 8500);
    expect(s.messages.at(-1)?.elapsedMs).toBe(7500);
  });
  it("also stops at an error", () => {
    let s = userMessage(createChat("c1"), "hi", [], null, 1000);
    s = applyEvent(s, { type: "error", conv_id: "c1", code: "crashed" }, 3000);
    expect(s.messages.at(-1)?.elapsedMs).toBe(2000);
  });
  it("is marked done or failed at once, not only after a reload", () => {
    let s = userMessage(createChat("c1"), "hi", [], null, 0);
    s = applyEvent(s, { type: "turn_end", conv_id: "c1", stop_reason: "end_turn" }, 10);
    expect(s.messages.at(-1)?.status).toBe("done");
    let e = userMessage(createChat("c1"), "hi", [], null, 0);
    e = applyEvent(e, { type: "error", conv_id: "c1", code: "crashed" }, 10);
    expect(e.messages.at(-1)?.status).toBe("error");
  });
  it("a reopened running answer counts from when it started", () => {
    const c = chatFromStored({ id: "c1", folder: "/w", running: true, choice: { agent: "codex", model: null, effort: null }, messages: [
      { seq: 2, role: "assistant", text: "part", agent: "codex", model: null, status: "running", images: [], tools: [], started_at: 5000 },
      { seq: 3, role: "assistant", text: "old", agent: "codex", model: null, status: "done", images: [], tools: [], started_at: 1000, elapsed_ms: 10 },
    ] });
    expect(c.messages.map((m) => m.startedAt)).toEqual([5000, undefined]);
  });
  it("is read from a saved answer", () => {
    const c = chatFromStored({ id: "c1", folder: "/w", running: false, choice: { agent: "codex", model: null, effort: null }, messages: [
      { seq: 1, role: "assistant", text: "x", agent: "codex", model: null, status: "done", images: [], tools: [], elapsed_ms: 4200 },
      { seq: 2, role: "assistant", text: "y", agent: "codex", model: null, status: "done", images: [], tools: [] },
    ] });
    expect(c.messages.map((m) => m.elapsedMs)).toEqual([4200, undefined]);
  });
});

describe("tool details", () => {
  const tool = (id: string, title: string, kind: "command" | "file_edit" | "other" = "command") => ({ type: "tool", conv_id: "c1", call_id: id, kind, title }) as const;
  it("keeps the title and takes the result by call id", () => {
    let s = userMessage(createChat("c1"), "hi");
    s = applyEvent(s, tool("a", "ls -la"));
    s = applyEvent(s, tool("b", "pwd"));
    s = applyEvent(s, { type: "tool_done", conv_id: "c1", call_id: "a", output: "x\ny", exit_code: 0, ok: true });
    const t = s.messages.at(-1)!.tools;
    expect(t.map((x) => [x.title, x.output, x.exitCode, x.ok])).toEqual([["ls -la", "x\ny", 0, true], ["pwd", undefined, undefined, undefined]]);
  });
  it("a result for a call whose start was missed is kept as a call of its own", () => {
    let s = userMessage(createChat("c1"), "hi");
    s = applyEvent(s, { type: "tool_done", conv_id: "c1", call_id: "z", output: "late", exit_code: 0, ok: true });
    expect(s.messages.at(-1)!.tools).toMatchObject([{ id: "z", kind: "other", title: "", output: "late", ok: true }]);
  });
  it("updates a relabelled call instead of adding another", () => {
    let s = userMessage(createChat("c1"), "hi");
    s = applyEvent(s, tool("f", "/a", "file_edit"));
    s = applyEvent(s, tool("f", "/a\n/b", "file_edit"));
    expect(s.messages.at(-1)!.tools).toHaveLength(1);
    expect(s.messages.at(-1)!.tools[0].title).toBe("/a\n/b");
  });
  it("is read from a saved answer", () => {
    const c = chatFromStored({ id: "c1", folder: "/w", running: false, choice: { agent: "codex", model: null, effort: null }, messages: [
      { seq: 1, role: "assistant", text: "x", agent: "codex", model: null, status: "done", images: [], tools: [{ kind: "command", title: "ls", output: "a", cut: true, exit_code: 2, ok: false }] },
    ] });
    expect(c.messages[0].tools[0]).toMatchObject({ kind: "command", title: "ls", output: "a", cut: true, exitCode: 2, ok: false });
  });
});

describe("a message sent during the answer", () => {
  it("sits right before the running answer, which keeps streaming", () => {
    let s = userMessage(createChat("c1"), "q");
    s = applyEvent(s, d("part "));
    s = steerMessage(s, "also this", ["data:x"]);
    s = applyEvent(s, d("more"));
    expect(s.messages.map((m) => [m.role, m.text])).toEqual([["user", "q"], ["user", "also this"], ["assistant", "part more"]]);
    expect(s.messages[1].images).toEqual(["data:x"]);
  });
  it("is not added when no answer runs", () => {
    const s = createChat("c1");
    expect(steerMessage(s, "x", [])).toBe(s);
  });
});

describe("thinking", () => {
  it("shows from the first thinking event until text or a tool arrives", () => {
    let s = userMessage(createChat("c1"), "hi");
    s = applyEvent(s, { type: "thinking", conv_id: "c1" });
    expect(s.messages.at(-1)?.thinking).toBe(true);
    s = applyEvent(s, d("ok"));
    expect(s.messages.at(-1)?.thinking).toBe(false);
    s = applyEvent(s, { type: "thinking", conv_id: "c1" });
    s = applyEvent(s, { type: "tool", conv_id: "c1", call_id: "a", kind: "command", title: "ls" });
    expect(s.messages.at(-1)?.thinking).toBe(false);
  });
  it("ends with the turn", () => {
    let s = userMessage(createChat("c1"), "hi");
    s = applyEvent(s, { type: "thinking", conv_id: "c1" });
    s = applyEvent(s, { type: "turn_end", conv_id: "c1", stop_reason: "end_turn" });
    expect(s.messages.at(-1)?.thinking).toBe(false);
  });
});

describe("work beside the answer", () => {
  const task = (id: string, state: "running" | "done" | "failed" | "stopped", over: Record<string, unknown> = {}) => ({ type: "task", conv_id: "c1", id, kind: "subagent", title: "general-purpose: Count files", background: false, state, detail: null, ...over }) as const;
  it("keeps each subagent of the answer by id, with its last step", () => {
    let s = userMessage(createChat("c1"), "q");
    s = applyEvent(s, task("a1", "running"));
    s = applyEvent(s, task("a1", "running", { detail: "Bash" }));
    s = applyEvent(s, task("a2", "running", { title: "explore: Find files" }));
    s = applyEvent(s, task("a1", "done", { detail: "There are 0 files" }));
    expect(s.messages.at(-1)!.tasks!.map((t) => [t.id, t.state, t.detail])).toEqual([["a1", "done", "There are 0 files"], ["a2", "running", null]]);
  });
  it("updates a background command on its answer also after that answer ended", () => {
    let s = userMessage(createChat("c1"), "q");
    s = applyEvent(s, task("b1", "running", { kind: "shell", title: "Sleep 25", background: true }));
    s = applyEvent(s, { type: "turn_end", conv_id: "c1", stop_reason: "end_turn" });
    s = applyEvent(s, task("b1", "done", { kind: "shell", title: "Sleep 25", background: true }));
    expect(s.messages.at(-1)!.tasks!.map((t) => t.state)).toEqual(["done"]);
  });
  it("opens an answer of its own when the agent continues by itself", () => {
    let s = userMessage(createChat("c1"), "q", [], { agent: "claude", model: "opus" }, 0);
    s = applyEvent(s, d("first"));
    s = applyEvent(s, { type: "turn_end", conv_id: "c1", stop_reason: "end_turn" }, 10);
    s = applyEvent(s, { type: "auto_turn", conv_id: "c1" }, 100);
    expect(s.running).toBe(true);
    expect(s.messages.at(-1)).toMatchObject({ role: "assistant", text: "", agent: "claude", model: "opus", startedAt: 100 });
    s = applyEvent(s, d("after the task"));
    s = applyEvent(s, { type: "turn_end", conv_id: "c1", stop_reason: "end_turn" }, 300);
    expect(s.messages.map((m) => m.text)).toEqual(["q", "first", "after the task"]);
    expect(s.messages.at(-1)!.elapsedMs).toBe(200);
  });
  it("keeps the latest plan and status on the answer", () => {
    let s = userMessage(createChat("c1"), "q");
    s = applyEvent(s, { type: "plan", conv_id: "c1", steps: [{ text: "Read", state: "done" }, { text: "Fix", state: "active" }] });
    s = applyEvent(s, { type: "status", conv_id: "c1", code: "retrying", attempt: 2, max: 10, delay_ms: 8000 });
    expect(s.messages.at(-1)!.plan!.map((p) => p.state)).toEqual(["done", "active"]);
    expect(s.messages.at(-1)!.agentStatus).toEqual({ code: "retrying", attempt: 2, max: 10, delayMs: 8000 });
    s = applyEvent(s, { type: "status", conv_id: "c1", code: "clear", attempt: null, max: null, delay_ms: null });
    expect(s.messages.at(-1)!.agentStatus).toBeUndefined();
  });
});

import { removeTurn } from "./chatStore";
describe("the switch line comes with the first message to the new agent", () => {
  const by = (agent: "claude" | "codex" | "agy") => ({ agent, model: null });
  const answered = (s: ReturnType<typeof createChat>) => applyEvent(s, { type: "turn_end", conv_id: "c1" } as never);
  it("a send to another agent than the last answer's is preceded by one line", () => {
    let s = answered(userMessage(createChat("c1"), "one", [], by("claude")));
    s = userMessage(s, "two", [], by("codex"));
    expect(s.messages.map((m) => m.role === "notice" ? m.text : m.role)).toEqual(["user", "assistant", "switched:codex", "user", "assistant"]);
    expect(collapseSwitchNotices(s.messages).find((x) => x.m.role === "notice")?.from).toBe("claude");
  });
  it("no line for the first message, the same agent, or the agent that answered last", () => {
    let s = answered(userMessage(createChat("c1"), "one", [], by("claude")));
    s = answered(userMessage(s, "two", [], by("claude")));
    expect(s.messages.some((m) => m.role === "notice")).toBe(false);
  });
  it("a refused send takes its line off screen with it", () => {
    const s = userMessage(answered(userMessage(createChat("c1"), "one", [], by("claude"))), "two", [], by("codex"));
    const mine = s.messages.findLast((m) => m.role === "user")!;
    expect(collapseSwitchNotices(removeTurn(s, mine).messages).map((x) => x.m.role)).toEqual(["user", "assistant"]);
  });
  it("an answer the old agent gives by itself after the switch keeps its own name, and the next send still draws the line", () => {
    let s = answered(userMessage(createChat("c1"), "one", [], { agent: "claude", model: "opus" }));
    s = answered(applyEvent(s, { type: "auto_turn", conv_id: "c1", agent: "claude" }));
    expect(s.messages.at(-1)).toMatchObject({ agent: "claude", model: "opus" });
    s = answered(applyEvent(s, { type: "auto_turn", conv_id: "c1", agent: "agy" }));
    expect(s.messages.at(-1)).toMatchObject({ agent: "agy", model: null });
    s = userMessage(s, "two", [], by("codex"));
    expect(collapseSwitchNotices(s.messages).find((x) => x.m.role === "notice")?.from).toBe("agy");
  });
});

describe("permission requests", () => {
  const ask = { type: "approval" as const, conv_id: "c1", id: "a1", kind: "command" as const, title: "rm -rf build", always: false };
  it("a request shows until it is answered, and goes with the turn", () => {
    let s = userMessage(createChat("c1"), "q", [], { agent: "claude", model: null });
    s = applyEvent(s, ask);
    expect(s.approvals).toEqual([{ id: "a1", kind: "command", title: "rm -rf build", always: false, once: true }]);
    s = applyEvent(s, { type: "approval_done", conv_id: "c1", id: "a1" });
    expect(s.approvals ?? []).toEqual([]);
    s = applyEvent(s, ask);
    s = applyEvent(s, { type: "turn_end", conv_id: "c1", stop_reason: "end_turn" });
    expect(s.approvals ?? []).toEqual([]);
  });
});
