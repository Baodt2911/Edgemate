import { describe, expect, it } from "vitest";
import { formatElapsed, liveActivity, planProgress, turnTimeLabel } from "./turnStatus";

describe("formatElapsed", () => {
  it("writes seconds, then minutes, then hours", () => {
    expect([0, 999, 7_000, 59_999, 65_000, 3_600_000, 3_725_000].map(formatElapsed)).toEqual(["0s", "0s", "7s", "59s", "1m 5s", "1h 0m", "1h 2m"]);
  });
  it("never goes negative", () => {
    expect(formatElapsed(-5)).toBe("0s");
  });
});

describe("turnTimeLabel", () => {
  it("counts while the turn runs and says how long it took afterwards", () => {
    expect(turnTimeLabel({ running: true, startedAt: 1000, elapsedMs: undefined, status: "running" }, 8200, "en")).toBe("Working for 7s");
    expect(turnTimeLabel({ running: false, startedAt: 1000, elapsedMs: 7500, status: "done" }, 9999, "en")).toBe("Worked for 7s");
    expect(turnTimeLabel({ running: false, startedAt: 1000, elapsedMs: 2000, status: "error" }, 9999, "en")).toBe("Failed after 2s");
    expect(turnTimeLabel({ running: false, startedAt: undefined, elapsedMs: 2000, status: "interrupted" }, 9999, "en")).toBe("Interrupted after 2s");
    expect(turnTimeLabel({ running: false, startedAt: 1000, elapsedMs: 7500, status: "done" }, 9999, "vi")).toBe("Đã làm trong 7s");
  });
  it("says nothing when no time is known (an answer saved before it was kept)", () => {
    expect(turnTimeLabel({ running: false, startedAt: undefined, elapsedMs: undefined, status: "done" }, 9999, "en")).toBe("");
  });
});

describe("liveActivity", () => {
  const tool = (kind: "command" | "file_edit" | "other", title: string, ok?: boolean) => ({ kind, title, ok });
  it("is thinking while the model reasons", () => {
    expect(liveActivity({ thinking: true, tools: [], text: "" })).toEqual({ mode: "thinking" });
  });
  it("names the call that has no result yet", () => {
    expect(liveActivity({ thinking: false, text: "", tools: [tool("command", "ls", true), tool("command", "npm test")] })).toEqual({ mode: "tool", kind: "command", title: "npm test" });
    expect(liveActivity({ thinking: false, text: "", tools: [tool("other", "Skill: superpowers:brainstorming")] })).toEqual({ mode: "tool", kind: "other", title: "Skill: superpowers:brainstorming" });
  });
  it("is working when nothing else is known, and nothing once text streams", () => {
    expect(liveActivity({ thinking: false, text: "", tools: [] })).toEqual({ mode: "working" });
    expect(liveActivity({ thinking: false, text: "Hi", tools: [tool("command", "ls", true)] })).toEqual({ mode: "working" });
  });
  it("names a call that runs even after some text was shown", () => {
    expect(liveActivity({ thinking: false, text: "Let me check", tools: [tool("command", "npm test")] })).toEqual({ mode: "tool", kind: "command", title: "npm test" });
  });
});

describe("liveActivity beside the answer", () => {
  it("says compacting or retrying before anything else", () => {
    expect(liveActivity({ text: "", tools: [{ kind: "command", title: "ls" }], status: { code: "compacting" } })).toEqual({ mode: "compacting" });
    expect(liveActivity({ text: "", tools: [], status: { code: "retrying", attempt: 2, max: 10, delayMs: 8000 } })).toEqual({ mode: "retrying", attempt: 2, max: 10, delayMs: 8000 });
  });
  it("names the running subagents", () => {
    const tasks = [
      { id: "a", kind: "subagent", title: "explore: Find files", background: false, state: "running", detail: "Grep" },
      { id: "b", kind: "subagent", title: "review: Check", background: false, state: "done", detail: null },
      { id: "c", kind: "subagent", title: "general: Count", background: false, state: "running", detail: null },
    ] as const;
    expect(liveActivity({ text: "", tools: [{ kind: "other", title: "Agent: Count" }], tasks: [...tasks] })).toEqual({ mode: "subagents", count: 2, title: "general: Count" });
  });
});

describe("planProgress", () => {
  it("counts the steps done", () => {
    expect(planProgress([{ text: "a", state: "done" }, { text: "b", state: "active" }, { text: "c", state: "pending" }])).toEqual({ done: 1, total: 3 });
    expect(planProgress(undefined)).toBeNull();
    expect(planProgress([])).toBeNull();
  });
});
