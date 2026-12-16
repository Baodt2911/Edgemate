import { describe, it, expect } from "vitest";
import { agentSummary, bannerState, countedWindows, groupName, windowGroups, isSignedOut, bestWindow, contextLeft, contextPercent, dismissKey, otherAgents, resetText, ringLevel, settleQuota, windowLabel } from "./quota";
import type { AgentKind, Catalog, ContextState, ProviderStatus, QuotaState, QuotaWindow } from "./api";

const ctx = (used: number, window: number): ContextState => ({ conv_id: "c", agent: "claude", used, window, compact_threshold: null, compacted: false, at: 0 });
const win = (o: Partial<QuotaWindow> = {}): QuotaWindow => ({ id: "w", kind: "five_hour", window_mins: 300, bucket_name: null, used_percent: 10, resets_at: null, status: "ok", expired: false, ...o });
const quota = (windows: QuotaWindow[], o: Partial<QuotaState> = {}): QuotaState => ({ agent: "codex", windows, exhausted: false, warning: false, plan: null, fetched_at: 1, source: "live", ...o });
const prov = (o: Partial<ProviderStatus> = {}): ProviderStatus => ({ agent: "codex", auth_status: "signed_in", version: null, plan: null, login: "idle", ...o });

describe("ring helpers", () => {
  it("ring_level_thresholds", () => {
    expect(ringLevel(69)).toBe("ok");
    expect(ringLevel(70)).toBe("warn");
    expect(ringLevel(84)).toBe("warn");
    expect(ringLevel(85)).toBe("bad");
    expect(ringLevel(null)).toBe("none");
  });
  it("context_percent_floors_and_caps", () => {
    expect(contextPercent(ctx(1299, 2000))).toBe(64);
    expect(contextPercent(ctx(2500, 2000))).toBe(100);
    expect(contextPercent(ctx(5, 0))).toBeNull();
    expect(contextPercent(ctx(0, 2000))).toBe(0);
    expect(contextPercent(null)).toBeNull();
  });
  it("context_left_never_negative", () => {
    expect(contextLeft(ctx(1500, 2000))).toBe(500);
    expect(contextLeft(ctx(2500, 2000))).toBe(0);
  });
});

describe("quota windows", () => {
  it("best_window_ignores_expired", () => {
    const q = quota([win({ id: "a", used_percent: 95, expired: true }), win({ id: "b", used_percent: 40 }), win({ id: "c", used_percent: 20 })]);
    expect(bestWindow(q)?.id).toBe("b");
    expect(bestWindow(quota([win({ expired: true })]))).toBeNull();
    expect(bestWindow(quota([]))).toBeNull();
  });
  it("window_labels_in_both_languages", () => {
    expect(windowLabel(win({ kind: "five_hour" }), "vi")).toBe("5 giờ");
    expect(windowLabel(win({ kind: "five_hour" }), "en")).toBe("5 hours");
    expect(windowLabel(win({ kind: "seven_day" }), "vi")).toBe("Tuần");
    expect(windowLabel(win({ kind: "seven_day" }), "en")).toBe("Weekly");
    expect(windowLabel(win({ kind: "seven_day_opus" }), "vi")).toBe("Tuần (Opus)");
    expect(windowLabel(win({ kind: "seven_day_sonnet" }), "en")).toBe("Weekly (Sonnet)");
    expect(windowLabel(win({ kind: "duration", window_mins: 180 }), "vi")).toBe("3 giờ");
    expect(windowLabel(win({ kind: "duration", window_mins: 2880 }), "vi")).toBe("2 ngày");
    expect(windowLabel(win({ kind: "duration", window_mins: 2880 }), "en")).toBe("2 days");
    expect(windowLabel(win({ kind: "overage", window_mins: null }), "vi")).toBe("Vượt mức");
    expect(windowLabel(win({ kind: "overage", window_mins: null }), "en")).toBe("Overage");
    expect(windowLabel(win({ kind: "duration", window_mins: 45 }), "vi")).toBe("45 phút");
    expect(windowLabel(win({ kind: "duration", window_mins: 45 }), "en")).toBe("45 min");
    expect(windowLabel(win({ kind: "duration", window_mins: 90 }), "en")).toBe("2 hours");
    expect(windowLabel(win({ kind: "duration", window_mins: null }), "en")).toBe("Other");
  });
  it("reset_text_relative_then_absolute", () => {
    const now = 1_800_000_000;
    expect(resetText(win({ resets_at: now + 2 * 3600 + 14 * 60 }), now, "vi")).toBe("đặt lại sau 2 giờ 14 phút");
    expect(resetText(win({ resets_at: now + 14 * 60 }), now, "vi")).toBe("đặt lại sau 14 phút");
    expect(resetText(win({ resets_at: now + 3 * 3600 }), now, "en")).toBe("resets in 3 h");
    expect(resetText(win({ resets_at: null }), now, "vi")).toBe("");
    // Over 24 h: a clock time and the weekday (local time).
    const at = new Date(2027, 0, 14, 14, 30); // a Thursday
    expect(resetText(win({ resets_at: Math.floor(at.getTime() / 1000) }), Math.floor(at.getTime() / 1000) - 3 * 86400, "vi")).toBe("đặt lại lúc 14:30 thứ Năm");
    expect(resetText(win({ resets_at: Math.floor(at.getTime() / 1000) }), Math.floor(at.getTime() / 1000) - 3 * 86400, "en")).toBe("resets at 14:30 Thursday");
  });
  it("agent_summary_for_agy_signed_out_and_ok", () => {
    // agy reports quota now; only an agy too old for `agy usage` says it cannot.
    expect(agentSummary(quota([], { agent: "agy" }), prov({ agent: "agy" }), "vi")).toBe("chưa có số liệu");
    expect(agentSummary(quota([], { agent: "agy", source: "unsupported" }), prov({ agent: "agy" }), "vi")).toBe("agy này không báo quota (cần agy 1.5.22 trở lên)");
    expect(agentSummary(quota([win({ used_percent: 30, bucket_name: "Gemini Models" })], { agent: "agy" }), prov({ agent: "agy" }), "en")).toBe("30% · Gemini · 5 hours");
    expect(agentSummary(quota([win()]), prov({ auth_status: "signed_out" }), "vi")).toBe("chưa đăng nhập");
    expect(agentSummary(quota([win({ used_percent: 42 })]), prov(), "vi")).toBe("42% · 5 giờ");
    expect(agentSummary(quota([win({ used_percent: 42 })]), undefined, "en")).toBe("42% · 5 hours");
    expect(agentSummary(quota([]), prov(), "vi")).toBe("chưa có số liệu");
    expect(agentSummary(quota([win({ expired: true })]), prov(), "vi")).toBe("đã đặt lại, sẽ cập nhật ở lượt tới");
  });
});

describe("settleQuota (the dock's clock applies the reset time)", () => {
  it("expires_windows_and_clears_exhausted_and_warning", () => {
    const q = quota([win({ used_percent: 100, status: "rejected", resets_at: 1000 })], { exhausted: true, warning: true });
    const later = settleQuota(q, 1001);
    expect(later.windows[0].expired).toBe(true);
    expect(later.exhausted).toBe(false);
    expect(later.warning).toBe(false);
    expect(settleQuota(q, 999).exhausted).toBe(true);
  });
  it("claude_five_hour_reset_clears_exhausted_while_seven_day_is_live", () => {
    const q = quota([win({ id: "five_hour", used_percent: 100, status: "rejected", resets_at: 1000 }), win({ id: "seven_day", kind: "seven_day", used_percent: 30, resets_at: 90000 })], { agent: "claude", exhausted: true });
    expect(settleQuota(q, 999).exhausted).toBe(true);
    expect(settleQuota(q, 1001).exhausted).toBe(false);
  });
  it("codex_flag_goes_stale_after_a_reset_but_a_full_live_window_stands", () => {
    const flagged = quota([win({ id: "p", resets_at: 1000 }), win({ id: "s", kind: "seven_day", used_percent: 40, resets_at: 90000 })], { exhausted: true });
    expect(settleQuota(flagged, 999).exhausted).toBe(true);
    expect(settleQuota(flagged, 1001).exhausted).toBe(false);
    const full = quota([win({ id: "p", resets_at: 1000 }), win({ id: "s", kind: "seven_day", used_percent: 100, resets_at: 90000 })]);
    expect(settleQuota(full, 1001).exhausted).toBe(true);
  });
});

describe("warning band", () => {
  it("banner_for_ninety_percent", () => {
    const w = win({ used_percent: 94 });
    expect(bannerState(quota([w]), true)).toEqual({ level: "warning", window: w });
    expect(bannerState(quota([win({ used_percent: 89 })]), true)).toBeNull();
    expect(bannerState(quota([w]), false)).toBeNull();
  });
  it("banner_for_exhausted", () => {
    const a = win({ id: "a", used_percent: 30 });
    const b = win({ id: "b", kind: "seven_day", used_percent: 100, status: "rejected" });
    const s = bannerState(quota([a, b], { exhausted: true }), true);
    expect(s?.level).toBe("exhausted");
    expect(s?.window?.id).toBe("b");
    // Exhausted with no window at all (an error said so): still shown, no window.
    expect(bannerState(quota([], { exhausted: true }), true)).toEqual({ level: "exhausted", window: null });
  });
  it("banner_for_claude_allowed_warning_below_ninety", () => {
    const w = win({ used_percent: 80, status: "warning" });
    expect(bannerState(quota([w], { agent: "claude" }), true)?.level).toBe("warning");
  });
  it("banner_without_percentage_for_claude", () => {
    const w = win({ used_percent: null, status: "warning" });
    expect(bannerState(quota([w], { agent: "claude" }), true)).toEqual({ level: "warning", window: w });
  });
  it("expired_window_does_not_show_banner", () => {
    const w = win({ used_percent: 100, status: "rejected", resets_at: 1000 });
    const q = quota([w], { exhausted: true, warning: true });
    expect(bannerState(q, true, 999)?.level).toBe("exhausted");
    expect(bannerState(q, true, 1001)).toBeNull();
    expect(bannerState(quota([{ ...w, expired: true }], { exhausted: true, warning: true }), true)).toBeNull();
  });
  it("dismiss_key_changes_with_level_agent_and_reset_time", () => {
    const w = win({ id: "w1", resets_at: 100 });
    const k = dismissKey("codex", "warning", w);
    expect(k).toBe("codex|warning|w1|100");
    expect(dismissKey("codex", "exhausted", w)).not.toBe(k);
    expect(dismissKey("claude", "warning", w)).not.toBe(k);
    expect(dismissKey("codex", "warning", { ...w, resets_at: 200 })).not.toBe(k);
    expect(dismissKey("codex", "exhausted", null)).toBe("codex|exhausted||");
  });
  it("other_agents_disabled_when_exhausted_signed_out_or_not_installed", () => {
    const cat = (agent: AgentKind, status: Catalog["status"]): Catalog => ({ agent, status, models: [], commands: [], skills: [], fetched_at: 0, cwd: "" });
    const catalogs: Record<AgentKind, Catalog | null> = { agy: cat("agy", "ready"), codex: cat("codex", "ready"), claude: cat("claude", "ready") };
    const quotas = [quota([], { agent: "agy" }), quota([win({ used_percent: 100, status: "rejected" })], { agent: "codex", exhausted: true }), quota([win({ used_percent: 3 })], { agent: "claude" })];
    const by = (xs: ReturnType<typeof otherAgents>) => Object.fromEntries(xs.map((x) => [x.agent, x.disabled]));
    // From claude: agy is fine, codex has no quota left.
    expect(by(otherAgents("claude", quotas, [], catalogs, "vi"))).toEqual({ agy: false, codex: true });
    // From codex: signed-out claude and a missing agy CLI are not offered.
    const out = otherAgents("codex", quotas, [prov({ agent: "claude", auth_status: "signed_out" })], { ...catalogs, agy: cat("agy", "not_found") }, "vi");
    expect(by(out)).toEqual({ agy: true, claude: true });
    expect(out.find((x) => x.agent === "claude")?.label).toBe("Claude · chưa đăng nhập");
    // The catalog alone can know it too.
    expect(by(otherAgents("codex", quotas, [], { ...catalogs, claude: cat("claude", "signed_out") }, "vi")).claude).toBe(true);
    expect(otherAgents("claude", quotas, [], catalogs, "vi").find((x) => x.agent === "codex")?.label).toBe("Codex · hết quota");
  });
  it("a_fresh_signed_in_status_beats_a_catalog_that_still_says_signed_out", () => {
    const cat = (agent: AgentKind, status: Catalog["status"]): Catalog => ({ agent, status, models: [], commands: [], skills: [], fetched_at: 0, cwd: "" });
    const catalogs: Record<AgentKind, Catalog | null> = { agy: cat("agy", "ready"), codex: cat("codex", "ready"), claude: cat("claude", "signed_out") };
    const quotas = [quota([], { agent: "agy" }), quota([win({ used_percent: 3 })], { agent: "codex" }), quota([win({ used_percent: 3 })], { agent: "claude" })];
    const claude = (ps: ProviderStatus[]) => otherAgents("codex", quotas, ps, catalogs, "vi").find((x) => x.agent === "claude")!;
    expect(claude([]).disabled).toBe(true);
    expect(claude([prov({ agent: "claude", auth_status: "signed_in" })])).toMatchObject({ disabled: false });
    expect(claude([prov({ agent: "claude", auth_status: "signed_in" })]).label).not.toContain("chưa đăng nhập");
    expect(claude([prov({ agent: "claude", auth_status: "signed_out" })]).disabled).toBe(true);
    expect(isSignedOut(prov({ auth_status: "signed_in" }), "signed_out")).toBe(false);
    expect(isSignedOut(prov({ auth_status: "unknown" }), "signed_out")).toBe(true);
    expect(isSignedOut(undefined, "ready")).toBe(false);
  });
});

describe("agy groups", () => {
  it("group names are short and windows come by group, shortest first", () => {
    expect(groupName("Gemini Models")).toBe("Gemini");
    expect(groupName("Claude and GPT models")).toBe("Claude & GPT");
    expect(groupName("codex")).toBe("codex");
    const q = quota([g("gemini-weekly", "Gemini Models", 6, "seven_day"), g("gemini-5h", "Gemini Models", 16), g("3p-weekly", "Claude and GPT models", 0, "seven_day"), g("3p-5h", "Claude and GPT models", 0)], { agent: "agy" });
    q.windows.forEach((w) => (w.window_mins = w.kind === "five_hour" ? 300 : 10080));
    expect(windowGroups(q).map((x) => [x.name, x.windows.map((w) => w.id)])).toEqual([["Gemini", ["gemini-5h", "gemini-weekly"]], ["Claude & GPT", ["3p-5h", "3p-weekly"]]]);
    expect(windowGroups(quota([win({ id: "a" }), win({ id: "b" })])).map((x) => x.name)).toEqual([null]);
    expect(windowLabel(q.windows[0], "vi")).toBe("Gemini · Tuần");
    expect(windowLabel(q.windows[0], "vi", false)).toBe("Tuần");
  });
  const g = (id: string, group: string, used: number, kind: QuotaWindow["kind"] = "five_hour") => win({ id, bucket_name: group, used_percent: used, kind });
  it("only the Gemini group counts for the ring, the band and exhausted when it is there", () => {
    const q = quota([g("gemini-5h", "Gemini Models", 40), g("3p-5h", "Claude and GPT models", 100)], { agent: "agy" });
    expect(countedWindows(q).map((w) => w.id)).toEqual(["gemini-5h"]);
    expect(bestWindow(q)!.id).toBe("gemini-5h");
    expect(settleQuota(q, 0).exhausted).toBe(false);
    expect(bannerState(q, true, 0)).toBeNull();
    const full = quota([g("gemini-5h", "Gemini Models", 100), g("3p-5h", "Claude and GPT models", 10)], { agent: "agy" });
    expect(settleQuota(full, 0).exhausted).toBe(true);
    expect(bannerState(full, true, 0)!.window!.id).toBe("gemini-5h");
  });
  it("without a Gemini group, and for other agents, every window counts", () => {
    expect(countedWindows(quota([g("3p-5h", "Claude and GPT models", 95)], { agent: "agy" })).length).toBe(1);
    expect(countedWindows(quota([g("gemini-5h", "Gemini Models", 1), g("x", "Other", 2)])).length).toBe(2);
  });
});
