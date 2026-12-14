import { describe, it, expect, vi, afterEach } from "vitest";
import { mount, unmount, flushSync } from "svelte";
import QuotaBanner from "./QuotaBanner.svelte";
import { dismissKey } from "$lib/quota";
import type { AgentKind, Catalog, ProviderStatus, QuotaState, QuotaWindow } from "$lib/api";

const NOW = 1_800_000_000;
const win = (o: Partial<QuotaWindow> = {}): QuotaWindow => ({ id: "w", kind: "five_hour", window_mins: 300, bucket_name: null, used_percent: 94, resets_at: NOW + 80 * 60, status: "ok", expired: false, ...o });
const q = (agent: AgentKind, windows: QuotaWindow[] = [], o: Partial<QuotaState> = {}): QuotaState => ({ agent, windows, exhausted: false, warning: false, plan: null, fetched_at: 1, source: "live", ...o });
const cat = (agent: AgentKind, status: Catalog["status"] = "ready"): Catalog => ({ agent, status, models: [], commands: [], skills: [], fetched_at: 0, cwd: "" });
const catalogs: Record<AgentKind, Catalog | null> = { agy: cat("agy"), codex: cat("codex"), claude: cat("claude") };
let app: ReturnType<typeof mount> | null = null;
function render(p: Partial<{ agent: AgentKind; quotas: QuotaState[]; show: boolean; running: boolean; dismissed: string | null; ondismiss: (k: string) => void; onswitch: (a: AgentKind) => void; providers: ProviderStatus[]; lang: "vi" | "en" }> = {}) {
  app = mount(QuotaBanner, { target: document.body, props: { lang: p.lang ?? "vi", agent: p.agent ?? "codex", quotas: p.quotas ?? [q("codex", [win()])], now: NOW, providers: p.providers ?? [], catalogs, show: p.show ?? true, running: p.running ?? false, dismissed: p.dismissed ?? null, ondismiss: p.ondismiss ?? (() => {}), onswitch: p.onswitch ?? (() => {}) } });
  flushSync();
}
const band = () => document.body.querySelector<HTMLElement>(".qband");
afterEach(() => { if (app) unmount(app); app = null; document.body.innerHTML = ""; });

describe("QuotaBanner", () => {
  it("shows_texts_verbatim", () => {
    render();
    expect(band()!.textContent).toContain("Codex đã dùng 94% khung 5 giờ (đặt lại sau 1 giờ 20 phút)");
    unmount(app!); document.body.innerHTML = "";
    render({ quotas: [q("codex", [win({ used_percent: 100, status: "rejected" })], { exhausted: true })] });
    expect(band()!.textContent).toContain("Codex đã hết quota (đặt lại sau 1 giờ 20 phút)");
    unmount(app!); document.body.innerHTML = "";
    render({ agent: "claude", quotas: [q("claude", [win({ used_percent: null, status: "warning" })])] });
    expect(band()!.textContent).toContain("Claude báo sắp hết quota khung 5 giờ");
    expect(band()!.textContent).not.toMatch(/\d+%/);
  });
  it("dismiss_hides_until_worse", () => {
    const ondismiss = vi.fn();
    render({ ondismiss });
    band()!.querySelector<HTMLButtonElement>(".qx")!.click();
    expect(ondismiss).toHaveBeenCalledWith(dismissKey("codex", "warning", win()));
    unmount(app!); document.body.innerHTML = "";
    // Dismissed at "warning": still hidden at the same level, back when exhausted.
    render({ dismissed: dismissKey("codex", "warning", win()) });
    expect(band()).toBeNull();
    unmount(app!); document.body.innerHTML = "";
    const worse = win({ used_percent: 100, status: "rejected" });
    render({ dismissed: dismissKey("codex", "warning", win()), quotas: [q("codex", [worse], { exhausted: true })] });
    expect(band()).not.toBeNull();
  });
  it("dismiss_returns_after_new_period", () => {
    render({ dismissed: dismissKey("codex", "warning", win({ resets_at: NOW - 999 })) });
    expect(band()).not.toBeNull();
  });
  it("switch_button_disabled_while_running", () => {
    render({ running: true });
    const b = band()!.querySelector<HTMLButtonElement>(".qswitch")!;
    expect(b.disabled).toBe(true);
    expect(b.title).toBe("Dừng câu trả lời trước khi đổi agent");
  });
  it("hidden_when_show_quota_is_off", () => {
    render({ show: false });
    expect(band()).toBeNull();
  });
  it("menu_lists_two_other_agents_with_status", () => {
    const onswitch = vi.fn();
    render({ onswitch, quotas: [q("agy"), q("codex", [win()]), q("claude", [win({ used_percent: 7 })])], providers: [{ agent: "agy", auth_status: "signed_in", version: null, plan: null, login: "idle" }] });
    band()!.querySelector<HTMLButtonElement>(".qswitch")!.click();
    flushSync();
    const items = [...document.body.querySelectorAll<HTMLButtonElement>(".qmenu button")];
    expect(items.map((x) => x.textContent!.trim())).toEqual(["Antigravity · agy không báo quota", "Claude · 7% · 5 giờ"]);
    items[1].click();
    expect(onswitch).toHaveBeenCalledWith("claude");
    flushSync();
    expect(document.body.querySelector(".qmenu")).toBeNull();
  });
});
