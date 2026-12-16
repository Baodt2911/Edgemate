import { describe, it, expect, vi, afterEach } from "vitest";
import { mount, unmount, flushSync } from "svelte";
import QuotaRing from "./QuotaRing.svelte";
import type { AgentKind, ProviderStatus, QuotaState, QuotaWindow } from "$lib/api";

const NOW = 1_800_000_000;
const win = (o: Partial<QuotaWindow> = {}): QuotaWindow => ({ id: "w", kind: "five_hour", window_mins: 300, bucket_name: null, used_percent: 40, resets_at: NOW + 3600, status: "ok", expired: false, ...o });
const q = (agent: AgentKind, windows: QuotaWindow[] = [], o: Partial<QuotaState> = {}): QuotaState => ({ agent, windows, exhausted: false, warning: false, plan: null, fetched_at: 1, source: "live", ...o });
const prov = (agent: AgentKind, o: Partial<ProviderStatus> = {}): ProviderStatus => ({ agent, auth_status: "signed_in", version: null, plan: null, login: "idle", ...o });
const providers = [prov("agy"), prov("codex"), prov("claude")];
let app: ReturnType<typeof mount> | null = null;
function render(p: { agent?: AgentKind; quotas?: QuotaState[]; show?: boolean; onrefresh?: () => void } = {}) {
  app = mount(QuotaRing, { target: document.body, props: { lang: "vi", agent: p.agent ?? "codex", quotas: p.quotas ?? [q("agy"), q("codex", [win()]), q("claude")], providers, now: NOW, show: p.show ?? true, onrefresh: p.onrefresh ?? (() => {}) } });
  flushSync();
}
const ring = () => document.body.querySelector<HTMLElement>(".ring");
const open = () => { ring()!.click(); flushSync(); };
afterEach(() => { if (app) unmount(app); app = null; document.body.innerHTML = ""; });

describe("QuotaRing", () => {
  it("agy_shows_its_gemini_group_and_lists_every_group", () => {
    const gemWeek = win({ id: "gemini-weekly", kind: "seven_day", window_mins: 10080, bucket_name: "Gemini Models", used_percent: 6 });
    const gem = win({ id: "gemini-5h", bucket_name: "Gemini Models", used_percent: 30 });
    const other = win({ id: "3p-5h", bucket_name: "Claude and GPT models", used_percent: 95 });
    render({ agent: "agy", quotas: [q("agy", [gemWeek, gem, other]), q("codex", [win()]), q("claude")] });
    expect(ring()!.textContent).toContain("30");
    expect(ring()!.classList.contains("ok")).toBe(true);
    open();
    // One short heading per group, rows under it by window only, the 5-hour one first.
    expect([...document.body.querySelectorAll(".rpop .rgrp")].map((e) => e.textContent)).toEqual(["Gemini", "Claude & GPT"]);
    expect([...document.body.querySelectorAll(".rpop .rwin .rwn")].map((e) => e.textContent)).toEqual(["5 giờ", "Tuần", "5 giờ"]);
  });
  it("a_weekly_window_without_a_number_shows_its_status_not_the_five_hour_figures", () => {
    const five = win({ id: "five_hour", used_percent: 70 });
    const week = win({ id: "seven_day", kind: "seven_day", window_mins: 10080, used_percent: null, status: "warning" });
    render({ agent: "codex", quotas: [q("agy"), q("codex", [win()]), q("claude", [five, week])] });
    open();
    const row = [...document.body.querySelectorAll(".rother")][1];
    expect(row.querySelector(".rwn")!.textContent).toBe("Tuần");
    expect(row.querySelector(".rwp")!.textContent).toBe("sắp hết");
    expect(row.querySelector<HTMLElement>(".rbar i")!.style.width).toBe("0%");
    expect(row.textContent).not.toContain("70");
  });
  it("group_headings_are_headings_for_screen_readers", () => {
    render({ agent: "agy", quotas: [q("agy", [win({ id: "gemini-5h", bucket_name: "Gemini Models" })]), q("codex", [win()]), q("claude")] });
    open();
    const h = document.body.querySelector(".rgrp")!;
    expect([h.getAttribute("role"), h.getAttribute("aria-level")]).toEqual(["heading", "3"]);
  });
  it("another_agents_row_names_only_the_window_so_it_never_ends_in_an_ellipsis", () => {
    // Every agent's row shows its weekly window, even when the 5-hour one is fuller.
    const gem5 = win({ id: "gemini-5h", bucket_name: "Gemini Models", used_percent: 21 });
    const gemW = win({ id: "gemini-weekly", kind: "seven_day", window_mins: 10080, bucket_name: "Gemini Models", used_percent: 6 });
    const other = win({ id: "3p-weekly", kind: "seven_day", window_mins: 10080, bucket_name: "Claude and GPT models", used_percent: 90 });
    const claude5 = win({ id: "five_hour", used_percent: 70 });
    const claudeW = win({ id: "seven_day", kind: "seven_day", window_mins: 10080, used_percent: 53 });
    render({ agent: "codex", quotas: [q("agy", [gem5, gemW, other]), q("codex", [win()]), q("claude", [claude5, claudeW])] });
    open();
    const rows = [...document.body.querySelectorAll(".rother")];
    expect(rows.map((r) => [r.querySelector(".rwn")!.textContent, r.querySelector(".rwp")!.textContent])).toEqual([["Tuần", "6%"], ["Tuần", "53%"]]);
    expect(rows[0].querySelector(".rwn")!.getAttribute("title")).toBe("Gemini · Tuần");
  });
  it("an_old_agy_says_it_cannot_report", () => {
    render({ agent: "agy", quotas: [q("agy", [], { source: "unsupported" }), q("codex", [win()]), q("claude")] });
    open();
    expect(document.body.querySelector(".rpop")!.textContent).toContain("agy này không báo quota (cần agy 1.5.22 trở lên)");
  });
  it("hidden_when_show_is_false", () => { render({ show: false }); expect(ring()).toBeNull(); });
  it("shows_best_window_percent_and_colour", () => {
    render({ quotas: [q("agy"), q("codex", [win({ id: "a", used_percent: 40 }), win({ id: "b", used_percent: 88 })]), q("claude")] });
    expect(ring()!.textContent).toContain("88");
    expect(ring()!.classList.contains("bad")).toBe(true);
  });
  it("exhausted_shows_bang", () => {
    render({ quotas: [q("agy"), q("codex", [win({ used_percent: 100, status: "rejected" })], { exhausted: true }), q("claude")] });
    expect(ring()!.textContent).toContain("!");
    expect(ring()!.classList.contains("bad")).toBe(true);
  });
  it("an_expired_window_does_not_stay_red", () => {
    render({ quotas: [q("agy"), q("codex", [win({ used_percent: 100, status: "rejected", resets_at: NOW - 5 })], { exhausted: true }), q("claude")] });
    expect(ring()!.classList.contains("bad")).toBe(false);
    expect(ring()!.textContent).not.toContain("!");
  });
  it("claude_without_data_is_grey_with_note", () => {
    render({ agent: "claude" });
    expect(ring()!.classList.contains("none")).toBe(true);
    open();
    expect(document.body.querySelector(".rpop")!.textContent).toContain("Claude báo quota trong lúc trả lời; chưa có số liệu");
  });
  it("popover_lists_windows_and_other_agents", () => {
    render({ quotas: [q("agy"), q("codex", [win({ id: "a", used_percent: 40 }), win({ id: "b", kind: "seven_day", used_percent: 12 })]), q("claude", [win({ used_percent: 7 })])] });
    open();
    const pop = document.body.querySelector(".rpop")!;
    expect(pop.querySelectorAll(".rwin").length).toBe(2);
    expect(pop.textContent).toContain("Tuần");
    expect(pop.textContent).toContain("đặt lại sau 1 giờ");
    const rows = pop.querySelectorAll(".rother");
    expect(rows.length).toBe(2);
    expect(rows[0].textContent).toContain("chưa có số liệu");
    expect(pop.querySelector(".rp-h strong")!.textContent).toBe("Codex");
    expect(pop.querySelectorAll(".rp-h img, .rother img").length).toBe(3);
    expect(rows[0].querySelector(".rbar")).toBeNull();
    // No weekly window known: the fullest one.
    expect(rows[1].querySelector(".rwn")!.textContent).toBe("5 giờ");
    expect(rows[1].querySelector(".rwp")!.textContent).toBe("7%");
    expect(rows[1].querySelector<HTMLElement>(".rbar i")!.style.width).toBe("7%");
  });
  it("opening_popover_calls_refresh", () => {
    const onrefresh = vi.fn();
    render({ onrefresh });
    expect(onrefresh).not.toHaveBeenCalled();
    open();
    expect(onrefresh).toHaveBeenCalledTimes(1);
    open(); // closing does not ask again
    expect(onrefresh).toHaveBeenCalledTimes(1);
  });
  it("popover_shows_plan_bar_updated_time_and_status_without_a_number", () => {
    const at = new Date(2027, 0, 14, 9, 5).getTime() / 1000;
    render({ quotas: [q("agy"), q("codex", [win({ id: "a", used_percent: 40 }), win({ id: "b", kind: "seven_day", used_percent: null, status: "warning" })], { plan: "pro", fetched_at: at }), q("claude")] });
    open();
    const pop = document.body.querySelector(".rpop")!;
    expect(pop.querySelector(".rplan")!.textContent).toBe("Pro");
    // Every window has a bar of the same length; one without a number stays empty.
    const bars = [...pop.querySelectorAll<HTMLElement>(".rwin .rbar > i")];
    expect(bars.map((b) => b.style.width)).toEqual(["40%", "0%"]);
    const rows = pop.querySelectorAll(".rwin");
    expect(rows[1].textContent).toContain("sắp hết");
    expect(rows[1].textContent).not.toContain("–");
    expect(pop.textContent).toContain("cập nhật lúc 09:05");
  });
  it("popover_says_all_expired_when_every_window_has_reset", () => {
    render({ quotas: [q("agy"), q("codex", [win({ id: "a", resets_at: NOW - 10 }), win({ id: "b", kind: "seven_day", resets_at: NOW - 5 })]), q("claude")] });
    open();
    const pop = document.body.querySelector(".rpop")!;
    expect(pop.querySelector(".rsub.allold")!.textContent).toContain("đã đặt lại, sẽ cập nhật ở lượt tới");
  });
  it("popover_has_no_plan_or_time_line_without_data", () => {
    render({ quotas: [q("agy"), q("codex", [win()], { plan: null, fetched_at: 0 }), q("claude")] });
    open();
    const pop = document.body.querySelector(".rpop")!;
    expect(pop.querySelector(".rplan")).toBeNull();
    expect(pop.textContent).not.toContain("cập nhật lúc");
  });
});
