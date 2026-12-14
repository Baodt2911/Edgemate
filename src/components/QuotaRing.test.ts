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
  it("hidden_for_agy", () => { render({ agent: "agy" }); expect(ring()).toBeNull(); });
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
    expect(rows[0].textContent).toContain("agy không báo quota");
    expect(rows[1].textContent).toContain("7% · 5 giờ");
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
});
