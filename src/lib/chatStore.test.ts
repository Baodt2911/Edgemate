import { expect, test, describe, it } from "vitest";
import { applyEvent, canChangeFolder, canStartNewChat, createChat, revertLastTurn, userMessage, chatFromStored } from "./chatStore";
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
  expect(summarizeActivity(s.messages.at(-1)!.tools)).toEqual({ commands: 2, files: 0 });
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
      { seq: 2, role: "assistant", text: "partial", agent: "codex", model: "gpt", status: "interrupted", images: [], tools: [{ kind: "command" }] },
      { seq: 3, role: "notice", text: "switched:claude", agent: "claude", model: null, status: "done", images: [], tools: [] },
    ],
  });
  expect(s.convId).toBe("c9");
  expect(s.running).toBe(false);
  expect(s.messages[0]).toMatchObject({ role: "user", text: "look", imagePaths: ["/d/a.png"], images: [] });
  expect(s.messages[1]).toMatchObject({ role: "assistant", text: "partial", agent: "codex", model: "gpt", status: "interrupted" });
  expect(s.messages[1].tools).toEqual([{ kind: "command", title: "" }]);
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
    expect(shown([user(), ai("codex"), sw("claude"), sw("agy"), sw("claude")])).toEqual(["user", "assistant", "switched:claude"]);
  });
  it("shows nothing when the switches end where they began", () => {
    expect(shown([user(), ai("codex"), sw("claude"), sw("agy"), sw("codex")])).toEqual(["user", "assistant"]);
  });
  it("keeps a switch that follows no answer of that agent yet", () => {
    expect(shown([user(), ai("codex"), sw("claude"), user(), ai("claude"), sw("agy")])).toEqual(["user", "assistant", "switched:claude", "user", "assistant", "switched:agy"]);
  });
  it("leaves other notices alone and keeps each message's own index", () => {
    const list: Msg[] = [user(), ai("codex"), { role: "notice", text: "context_moved", tools: [] }, sw("claude"), sw("agy")];
    const out = collapseSwitchNotices(list);
    expect(out.map((x) => x.i)).toEqual([0, 1, 2, 4]);
  });
});
