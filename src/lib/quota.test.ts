import { describe, it, expect } from "vitest";
import { agentSummary, bestWindow, contextLeft, contextPercent, resetText, ringLevel, settleQuota, windowLabel } from "./quota";
import type { ContextState, ProviderStatus, QuotaState, QuotaWindow } from "./api";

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
    expect(windowLabel(win({ kind: "overage", window_mins: null }), "vi")).toBe("Khác");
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
    expect(agentSummary(quota([], { agent: "agy" }), prov({ agent: "agy" }), "vi")).toBe("agy không báo quota");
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
});
