import { describe, expect, it } from "vitest";
import { contextCard, statusCard, usageCard } from "./commandCard";
import type { ContextState, ProviderStatus, QuotaState } from "./api";

const NOW = 1_800_000_000;
const q: QuotaState = {
  agent: "claude", exhausted: false, warning: false, plan: "team", fetched_at: NOW, source: "live",
  windows: [
    { id: "a", kind: "five_hour", window_mins: 300, bucket_name: null, used_percent: 68, resets_at: NOW + 3600, status: "ok", expired: false },
    { id: "b", kind: "seven_day", window_mins: null, bucket_name: null, used_percent: 42, resets_at: NOW + 86400, status: "ok", expired: false },
  ],
};
const ctx: ContextState = { conv_id: "c", agent: "claude", used: 50_000, window: 200_000, compact_threshold: null, compacted: false, at: 1 };
const p: ProviderStatus = { agent: "claude", auth_status: "signed_in", version: "2.1.348", plan: "team", login: "idle" };

describe("command cards", () => {
  it("usage: one row per window with its used fraction and reset", () => {
    const c = usageCard("claude", q, NOW, "en");
    expect(c.cmd).toBe("usage");
    expect(c.rows.map((r) => r.meter)).toEqual([0.68, 0.42]);
    expect(c.rows.every((r) => r.value.includes("%"))).toBe(true);
    expect(c.empty).toBeUndefined();
  });
  it("usage: nothing known yet", () => {
    expect(usageCard("codex", undefined, NOW, "en").empty).toBe("Not known yet");
    expect(usageCard("agy", { agent: "agy", windows: [], exhausted: false, warning: false, plan: null, fetched_at: 0, source: "unsupported" }, NOW, "en").empty).toBe("This agy does not report quota (needs agy 1.5.22 or newer)");
    expect(usageCard("codex", { ...q, windows: [] }, NOW, "en").empty).toBe("Not known yet");
    // A window whose reset came since it was read (its flag still says live) is not shown.
    const passed = { ...q, windows: q.windows.map((w) => ({ ...w, resets_at: NOW - 1, expired: false })) };
    expect(usageCard("claude", passed, NOW, "en").rows).toEqual([]);
  });
  it("status: agent, version, sign-in and plan, model, folder, context; never a session id", () => {
    const c = statusCard("claude", p, "opus", "high", "D:/w", ctx, "en");
    const v = c.rows.map((r) => r.value);
    expect(v).toEqual(["Claude", "2.1.348", "signed in · Team", "opus · high", "D:/w", "25%"]);
    for (const r of c.rows) expect(r.value).not.toMatch(/[0-9a-f]{8}-[0-9a-f]{4}/);
  });
  it("context: says when the agent compacts and that it just did", () => {
    const c = contextCard("claude", { ...ctx, compact_threshold: 160_000, compacted: true }, "en");
    expect(c.rows.map((r) => r.value).join(" | ")).toContain("160,000");
    expect(c.rows.map((r) => r.value).join(" | ")).toContain("just compacted");
  });
  it("context: used of the window, or nothing", () => {
    const c = contextCard("claude", ctx, "en");
    expect(c.rows[0].meter).toBe(0.25);
    expect(contextCard("claude", null, "en").empty).toBe("Not known yet");
  });
});
