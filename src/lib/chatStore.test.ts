import { expect, test } from "vitest";
import { applyEvent, canChangeFolder, canStartNewChat, createChat, revertLastTurn, userMessage } from "./chatStore";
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
