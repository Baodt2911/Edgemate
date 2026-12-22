import { expect, test, describe, it } from "vitest";
import { applyEvent, canChangeFolder, canStartNewChat, createChat, revertLastTurn, userMessage, chatFromStored, keepSending, steerMessage, transcript } from "./chatStore";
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

import { collapseSwitchNotices, type ChatState, type Msg } from "./chatStore";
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
  const tool = (id: string) => ({ type: "tool" as const, conv_id: "c1", call_id: id, kind: "command" as const, title: id });
  const rows = (s: ChatState) => transcript(s.messages, s.running).map(({ m }) => [m.role, m.text, m.tools.map((x) => x.title).join()]);
  const begun = () => applyEvent(applyEvent(userMessage(createChat("c1"), "q", [], null, 1000), d("before.")), tool("a"));
  it("sits after what the agent had shown, and the rest goes below it", () => {
    let s = steerMessage(begun(), "also this", ["data:x"]);
    expect(rows(s)).toEqual([["user", "q", ""], ["assistant", "before.", "a"], ["user", "also this", ""], ["assistant", "", ""]]);
    s = applyEvent(s, { type: "tool_done", conv_id: "c1", call_id: "a", output: "out", exit_code: 0, ok: true });
    s = applyEvent(applyEvent(s, tool("b")), d("after"));
    expect(rows(s)).toEqual([["user", "q", ""], ["assistant", "before.", "a"], ["user", "also this", ""], ["assistant", "after", "b"]]);
    const out = transcript(s.messages, true);
    expect(out[1].m.tools[0].output).toBe("out");
    expect(out[2].m.images).toEqual(["data:x"]);
    expect(out.map((x) => x.live)).toEqual([false, false, false, true]);
    expect([out[1].m.startedAt, out[3].m.startedAt]).toEqual([undefined, 1000]);
  });
  it("two messages split the answer twice, and the first part keeps its key", () => {
    const s = begun();
    const key = transcript(s.messages, true)[1].key;
    let x = applyEvent(steerMessage(s, "one", []), d("mid."));
    x = applyEvent(steerMessage(x, "two", []), d("end"));
    expect(rows(x).map((r) => r[1])).toEqual(["q", "before.", "one", "mid.", "two", "end"]);
    const keys = transcript(x.messages, true).map((r) => r.key);
    expect(keys[1]).toBe(key);
    expect(new Set(keys).size).toBe(keys.length);
  });
  it("sits right after the question while the agent has shown nothing", () => {
    const s = applyEvent(steerMessage(userMessage(createChat("c1"), "q"), "also", []), d("x"));
    expect(rows(s).map((r) => r[1])).toEqual(["q", "also", "x"]);
  });
  it("never cuts a word or a code block", () => {
    let s = applyEvent(userMessage(createChat("c1"), "q"), d("I will rea"));
    s = applyEvent(steerMessage(s, "S", []), d("d. Then"));
    expect(rows(s).map((r) => r[1])).toEqual(["q", "I will read.", "S", " Then"]);
    s = applyEvent(userMessage(createChat("c1"), "q"), d("```js\na\n"));
    s = applyEvent(steerMessage(s, "S", []), d("b\n```\nnext"));
    expect(rows(s).map((r) => r[1])).toEqual(["q", "```js\na\nb\n```\n", "S", "next"]);
  });
  it.each([
    ["a CRLF block", "```ts\r\na\r\n", "b\r\n```\r\n", "After."],
    ["a quoted block", "> ```\n> a\n", "> b\n> ```\n", "After."],
    ["a block in a list", "- ```\n  a\n", "  b\n  ```\n", "After."],
    ["a block with a marked line inside", "```\na\n", "```ts\nb\n```\n", "After."],
    ["an indented block", "Code:\n\n    a\n    b", "c\n    d\n", "\nAfter."],
    ["inline code", "run `npm", " ci`", " now"],
    ["a link", "see [the file](/a", "/b (1).ts)".replace(" (1)", ""), " now"],
    ["a bare link", "https://example.com/", "important/path?q=1", " now"],
    ["a link in angle brackets", "<https://example.com/", "a>", " now"],
    ["a file citation", ':codex-file-citation{path="/a', '/b.ts"}', " now"],
    ["indented code cut after a line", "Code:\n\n    a\n", "    b\n\n    c", "\n\nAfter."],
    ["inline code over two lines", "run `a", "\nb`", " now"],
    ["bold with underscores", "__very", " bold__", " now"],
    ["the word before a mark", "the", "", "`x` file"],
    ["a table", "|a|b|\n|-|-|\n|1|", "2|\n", "\nAfter."],
    ["bold text", "**very", " bold**", " now"],
    ["a name with a capital inside", "Open", "AI", " said"],
    ["decomposed Vietnamese", "Tie\u0302\u0301", "ng", " Việt"],
    ["an opening fence", "``", "`ts\na\n```\n", "After."],
    ["a fence shown inside a block", "```md\n> ```\n> a\n", "> ```\n```\n", "After."],
    ["a flag", "\u{1F1FB}", "\u{1F1F3}", " ok"],
    ["a word after its apostrophe", "don'", "t", " go"],
    ["an apostrophe", "don", "'t", " go"],
    ["a joined emoji", "\u{1F469}\u200d", "\u{1F4BB}", " ok"],
    ["a word touching the next block", "Checking", "", "\n\nFound it."],
  ])("finishes %s before the message", (_n, before, rest, after) => {
    let s = applyEvent(userMessage(createChat("c1"), "q"), d(before));
    s = applyEvent(steerMessage(s, "S", []), d(rest + after));
    const bare = (x: string) => x.replace(/^[\r\n]+|[\r\n]+$/g, ""); // which side a line end goes to does not show
    expect(rows(s).map((r) => bare(r[1]))).toEqual(["q", bare(before + rest), "S", bare(after)]);
  });
  it("a code block that was complete is not joined to what comes next", () => {
    let s = applyEvent(userMessage(createChat("c1"), "q"), d("```\na\n```"));
    s = applyEvent(steerMessage(s, "S", []), d("\n\nNext"));
    expect(rows(s).map((r) => r[1])).toEqual(["q", "```\na\n```", "S", "\n\nNext"]);
  });
  it("the running part knows the calls and subagents that still run above it", () => {
    const live = transcript(steerMessage(begun(), "S", []).messages, true).at(-1)!;
    expect(live.m.tools).toEqual([]);
    expect(live.whole?.tools.map((x) => x.title)).toEqual(["a"]);
  });
  it("a notice after the message stays under it and moves no other row", () => {
    const s = steerMessage(begun(), "S", []);
    const before = transcript(s.messages, true).map((r) => r.key);
    const n = transcript(applyEvent(s, { type: "notice", conv_id: "c1", code: "steer_refused" }).messages, true);
    expect(n.map((r) => r.m.text)).toEqual(["q", "before.", "S", "steer_refused", ""]);
    expect(n.filter((r) => r.m.role !== "notice").map((r) => r.key)).toEqual(before);
  });
  it("a refusal shows under the message it names, and moves no other row", () => {
    let s = applyEvent(steerMessage(begun(), "one", [], "s1"), d(" mid."));
    s = steerMessage(s, "two", [], "s2");
    const before = transcript(s.messages, true).map((r) => r.key);
    s = applyEvent(s, { type: "notice", conv_id: "c1", code: "steer_refused:s1" });
    const after = transcript(s.messages, true);
    expect(after.map((r) => r.m.text)).toEqual(["q", "before.", "one", "steer_refused:s1", " mid.", "two", ""]);
    expect(after.filter((r) => r.m.role !== "notice").map((r) => r.key)).toEqual(before);
  });
  it("a message sent before any output keeps the answer's key when a notice comes", () => {
    const s = applyEvent(steerMessage(userMessage(createChat("c1"), "q"), "S", []), tool("a"));
    const key = transcript(s.messages, true).at(-1)!.key;
    const n = applyEvent(s, { type: "notice", conv_id: "c1", code: "steer_refused" });
    expect(transcript(n.messages, true).at(-1)!.key).toBe(key);
  });
  it("a late result after a reload goes to the very call Rust names, never to the new answer", () => {
    let s = applyEvent(begun(), tool("b"));
    s = { ...s, running: false, messages: s.messages.map((m) => ({ ...m, tools: m.tools.map((t) => ({ ...t, id: undefined })) })) };
    const done = (id: string, ok: boolean, call: [number, number]) => ({ type: "tool_done" as const, conv_id: "c1", call_id: id, output: id, exit_code: null, ok, call });
    expect(applyEvent(s, done("b", true, [0, 1])).messages[1].tools.map((t) => t.ok)).toEqual([undefined, true]); // idle
    s = userMessage(s, "q2");
    s = applyEvent(applyEvent(s, done("b", true, [0, 1])), done("a", false, [0, 0]));
    expect(s.messages[1].tools.map((t) => [t.title, t.output, t.ok])).toEqual([["a", "a", false], ["b", "b", true]]);
    expect(s.messages[3].tools).toEqual([]);
    expect(applyEvent(s, done("new", true, [1, 0])).messages[3].tools).toHaveLength(1); // its start was never seen
  });
  it("a refusal saved before its message still shows under it", () => {
    const s = steerMessage(begun(), "one", [], "s1");
    const no: Msg = { role: "notice", text: "steer_refused:s1", tools: [] };
    const messages = [s.messages[0], no, ...s.messages.slice(1)];
    expect(transcript(messages, true).map((r) => r.m.text)).toEqual(["q", "before.", "one", "steer_refused:s1", ""]);
  });
  it("the last part stays when it has a plan or the answer failed", () => {
    const end = { type: "turn_end" as const, conv_id: "c1", stop_reason: "end" };
    const p = applyEvent(steerMessage(begun(), "S", []), { type: "plan", conv_id: "c1", steps: [{ text: "x", state: "done" }] });
    expect(transcript(applyEvent(p, end).messages, false).at(-1)!.m.plan).toHaveLength(1);
    const e = applyEvent(steerMessage(begun(), "S", []), { type: "error", conv_id: "c1", code: "crashed" });
    expect(transcript(e.messages, false).at(-1)!.m).toMatchObject({ role: "assistant", status: "error" });
  });
  it("a late result of an earlier answer goes to that answer", () => {
    let s = applyEvent(begun(), { type: "turn_end", conv_id: "c1", stop_reason: "end" });
    s = applyEvent(userMessage(s, "q2"), { type: "tool_done", conv_id: "c1", call_id: "a", output: "late", exit_code: 0, ok: true });
    expect(s.messages[1].tools[0].output).toBe("late");
    expect(s.messages[3].tools).toEqual([]);
  });
  it("a snapshot without the message keeps it at its own answer, one that has it shows it once", () => {
    const s = steerMessage(begun(), "S", [], "id-2");
    const mine = s.messages[1];
    const same: Msg = { ...mine, sendId: "id-1" }; // the same text at the same place, sent and saved before
    const next: Msg = { role: "assistant", text: "\u{1F600}Now", tools: [], agent: "claude" };
    const old = { ...s, messages: [s.messages[0], same, s.messages[2], next] };
    const kept = keepSending(old, [{ m: mine, nth: 0 }]);
    expect(kept.messages.map((m) => m.sendId)).toEqual([undefined, "id-1", "id-2", undefined, undefined]);
    expect(kept.messages[2]).toBe(mine);
    const saved = { ...old, messages: old.messages.map((m) => (m === same ? { ...mine, at: { text: 1, tools: 0, tasks: 0 } } : m)) };
    expect(keepSending(saved, [{ m: mine, nth: 0 }])).toBe(saved);
  });
  it("undoing a send that never started takes the messages sent into it along", () => {
    const s = userMessage(createChat("c1"), "q");
    const undone = removeTurn(steerMessage(s, "S", []), s.messages[0]);
    expect(undone).toMatchObject({ messages: [], running: false });
  });
  it("an answer that ends with nothing more leaves no empty part", () => {
    const s = applyEvent(steerMessage(begun(), "late", []), { type: "turn_end", conv_id: "c1", stop_reason: "end" }, 6000);
    expect(rows(s).map((r) => r[1])).toEqual(["q", "before.", "late"]);
    expect(transcript(s.messages, false)[1].m.elapsedMs).toBe(5000);
  });
  it("taking it back joins the answer again", () => {
    const s = steerMessage(begun(), "no", []);
    const messages = applyEvent(s, d("after")).messages.filter((m) => m.text !== "no");
    expect(rows({ ...s, messages }).map((r) => r[1])).toEqual(["q", "before.after"]);
  });
  it("a reopened chat shows the same, and one saved without a place shows it before the answer", () => {
    const row = { agent: null, model: null, status: "done" as const, images: [], tools: [] };
    const conv = (at: [number, number] | null) => chatFromStored({ id: "c1", folder: "/w", running: false, choice: { agent: "codex", model: null, effort: null }, messages: [
      { ...row, seq: 1, role: "user", text: "q" }, { ...row, seq: 3, role: "user", text: "S", at },
      { ...row, seq: 2, role: "assistant", text: "before.after", tools: ["a", "b"].map((title) => ({ kind: "command" as const, title, output: "", cut: false, exit_code: 0, ok: true })) },
    ] });
    expect(rows(conv([7, 1]))).toEqual([["user", "q", ""], ["assistant", "before.", "a"], ["user", "S", ""], ["assistant", "after", "b"]]);
    expect(rows(conv(null)).map((r) => r[1])).toEqual(["q", "S", "before.after"]);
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
