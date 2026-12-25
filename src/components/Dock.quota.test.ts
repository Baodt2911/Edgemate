import { describe, it, expect, vi, beforeEach, afterEach, afterAll } from "vitest";
import { mount, unmount, flushSync, tick } from "svelte";
import catalogs from "./fixtures/catalogs.json";

// The dock with quota warnings, switching agent in the chat, and sign-in prompts, against a fake Rust side.
const handlers: Record<string, (p: unknown) => void> = {};
let config: Record<string, unknown>;
const NOW = Math.floor(Date.now() / 1000);
const win = (o: Record<string, unknown> = {}) => ({ id: "w", kind: "five_hour", window_mins: 300, bucket_name: null, used_percent: 94, resets_at: NOW + 4800, status: "ok", expired: false, ...o });
const quota = (agent: string, windows: unknown[] = []) => ({ agent, windows, exhausted: false, warning: false, plan: null, fetched_at: 1, source: "live" });
const fake = {
  quotas: [] as unknown[],
  providers: [] as unknown[],
  catalogs: catalogs as { agent: string; status: string }[],
  sendPrompt: vi.fn(),
  switchAgent: vi.fn(),
  switchResult: "ok" as "ok" | "busy",
  login: vi.fn(),
  cancelLogin: vi.fn(),
};
vi.mock("#lib/api", async () => {
  const listen = (name: string) => (f: (p: unknown) => void) => { handlers[name] = f; return Promise.resolve(() => {}); };
  return {
    recoveryReady: async () => {},
    setDockCollapsed: async () => 52,
    dockCollapsed: () => Promise.resolve(false),
    beginRecovery: async () => ({epoch:1,snapshot:null}), saveRecovery: async () => true,
    getConfig: () => Promise.resolve(config),
    defaultHotkeys: () => Promise.resolve({ toggle: "Ctrl+Alt+A", new_chat: "Ctrl+N", model: "Ctrl+Shift+M" }),
    installHint: () => Promise.resolve({ command: null, url: null }),
    setConfig: () => Promise.resolve(config),
    setLastAgent: (a: string) => { config = { ...config, last_agent: a }; return Promise.resolve(config); },
    setAgentChoice: () => Promise.resolve(config),
    hotkeyError: () => Promise.resolve(null),
    dockVisible: () => Promise.resolve(true),
    glassBackground: () => Promise.resolve(null),
    glassMode: () => Promise.resolve("image"),
    focusDock: () => Promise.resolve(),
    hideDock: () => Promise.resolve(),
    agentCatalog: (agent: string) => Promise.resolve(fake.catalogs.find((c) => c.agent === agent)),
    onCatalogUpdated: listen("catalog"),
    onDockShown: listen("shown"),
    onDockHidden: listen("hidden"),
    onWallpaperChanged: listen("wall"),
    onAgentEvent: listen("agent"),
    onOpenSettings: listen("settings"),
    onOpenChat: listen("openChat"),
    onConfigUpdated: listen("config"),
    dockBounds: () => Promise.resolve({ min_width: 320, max_width: 960 }),
    setDockWidth: (w: number, c: boolean) => { (globalThis as { __dw?: (w: number, c: boolean) => void }).__dw?.(w, c); return Promise.resolve(w); },
    onDockDrag: listen("resizeDrag"),
    onDockResized: listen("resized"),
    chooseDefaultFolder: () => Promise.resolve(null),
    setAutostart: () => Promise.resolve(config),
    setHotkey: () => Promise.resolve(config),
    onHotkeyError: listen("hotkey"),
    onQuitBlocked: listen("quitBlocked"),
    onFilesDropping: listen("dropping"),
    onDragState: listen("drag"),
    onConversationUpdated: listen("updated"),
    renameConversation: () => Promise.resolve(),
    onConversationDeleted: listen("deleted"),
    onContextUpdated: listen("context"),
    onQuotaUpdated: listen("quota"),
    onUpdateState: listen("update"),
    updateState: () => Promise.resolve({ state: "idle" }),
    checkUpdate: () => Promise.resolve({ state: "up_to_date" }),
    macPushStatus: () => Promise.resolve("unsupported"),
    openAccessibilitySettings: () => Promise.resolve(),
    installUpdate: () => Promise.resolve(),
    onProviderUpdated: listen("provider"),
    contextOf: () => Promise.resolve(null),
    quotaState: (agent: string) => Promise.resolve(quota(agent)),
    quotaStates: () => Promise.resolve(fake.quotas),
    refreshQuota: (agent: string) => Promise.resolve(quota(agent)),
    // Rust always reports every agent; the ones a test leaves out read as signed in.
    providerStatus: () => Promise.resolve((["agy", "codex", "claude"] as const).map((agent) => (fake.providers as { agent: string }[]).find((p) => p.agent === agent) ?? { agent, auth_status: "signed_in", version: null, plan: null, login: "idle" })),
    refreshProvider: (agent: string) => Promise.resolve({ agent, auth_status: "unknown", version: null, plan: null, login: "idle" }),
    login: (...a: unknown[]) => { fake.login(...a); return Promise.resolve(); },
    cancelLogin: (...a: unknown[]) => { fake.cancelLogin(...a); return Promise.resolve(); },
    logout: () => Promise.resolve(),
    setPermission: () => Promise.resolve(config),
    pendingApprovals: () => Promise.resolve([]),
    answerApproval: () => Promise.resolve(),
    openCliTerminal: () => Promise.resolve(),
    listConversations: () => Promise.resolve([]),
    loadConversation: () => Promise.resolve(null),
    openConversation: () => Promise.resolve(),
    switchAgent: (...a: unknown[]) => { fake.switchAgent(...a); return fake.switchResult === "busy" ? Promise.reject("busy") : Promise.resolve(); },
    setChoice: () => Promise.resolve(),
    imageData: () => Promise.resolve(""),
    pasteImage: () => new Promise(() => {}),
    importDrop: () => new Promise(() => {}),
    steerPrompt: () => Promise.resolve(),
    sendPrompt: (...a: unknown[]) => { fake.sendPrompt(...a); return Promise.resolve(1); },
    searchFiles: () => new Promise(() => {}),
    openLocalFile: () => Promise.resolve(),
    cancelPrompt: () => Promise.resolve(),
  };
});

const saved = { ro: globalThis.ResizeObserver, mm: window.matchMedia, an: Element.prototype.animate, si: Element.prototype.scrollIntoView };
afterAll(() => {
  globalThis.ResizeObserver = saved.ro;
  window.matchMedia = saved.mm;
  Element.prototype.animate = saved.an;
  Element.prototype.scrollIntoView = saved.si;
});
globalThis.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} } as unknown as typeof ResizeObserver;
window.matchMedia = ((q: string) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
Element.prototype.animate = (() => ({ cancel() {}, finished: Promise.resolve() })) as unknown as typeof Element.prototype.animate;
Element.prototype.scrollIntoView = () => {};

const { default: Dock } = await import("./Dock.svelte");

async function settle() {
  for (let i = 0; i < 5; i++) { await tick(); await new Promise((r) => setTimeout(r, 0)); }
  flushSync();
}
const frame = () => new Promise((r) => setTimeout(r, 50)); // events are applied once per animation frame
let dock: ReturnType<typeof mount> | null = null;
afterEach(() => { if (dock) unmount(dock); dock = null; document.body.innerHTML = ""; });
beforeEach(() => {
  for (const k of Object.keys(handlers)) delete handlers[k];
  fake.quotas = [quota("codex", [win()])];
  fake.providers = [];
  fake.catalogs = catalogs as typeof fake.catalogs;
  fake.switchResult = "ok";
  fake.sendPrompt.mockClear(); fake.switchAgent.mockClear(); fake.login.mockClear(); fake.cancelLogin.mockClear();
});

async function launch(agent = "codex") {
  config = { hotkey_toggle: "Ctrl+Alt+A", dock_width: 420, language: "en", default_agent: agent, default_cwd: "/w", last_agent: agent, choices: {}, show_quota: true };
  dock = mount(Dock, { target: document.body });
  await settle();
  for (const c of fake.catalogs) handlers.catalog(c);
  await settle();
}
const box = () => document.querySelector("textarea") as HTMLTextAreaElement;
function type(v: string) { const ta = box(); ta.value = v; ta.setSelectionRange(v.length, v.length); ta.dispatchEvent(new Event("input", { bubbles: true })); flushSync(); }
async function sendFirst() {
  type("first question");
  (document.querySelector(".send") as HTMLButtonElement).click();
  await settle();
  return fake.sendPrompt.mock.calls[0][0] as string;
}
const byText = (sel: string, text: string) => [...document.querySelectorAll<HTMLElement>(sel)].find((e) => e.textContent?.includes(text));
async function chooseOther(name: string) {
  (document.querySelector(".qswitch") as HTMLButtonElement).click();
  flushSync();
  expect(document.querySelector(".qmenu")).toBeNull();
  byText(".picker .ag", name)!.click();
  await settle();
}

describe("quota warning in the dock", () => {
  it("use_other_agent_switches_saved_chat_without_sending", async () => {
    await launch();
    const conv = await sendFirst();
    handlers.agent({ type: "error", conv_id: conv, code: "quota_exceeded" });
    await frame();
    expect(document.querySelector(".err")!.textContent).toContain("used up the current quota");
    type("my next question");
    const card = document.querySelector(".err .qswitch") as HTMLButtonElement;
    expect(card).not.toBeNull();
    card.click();
    flushSync();
    expect(document.querySelector(".qmenu")).toBeNull();
    byText(".picker .ag", "Claude")!.click();
    await settle();
    expect(fake.switchAgent).toHaveBeenCalledTimes(1);
    expect(fake.switchAgent.mock.calls[0][0]).toBe(conv);
    expect(fake.switchAgent.mock.calls[0][1].agent).toBe("claude");
    expect(fake.sendPrompt).toHaveBeenCalledTimes(1); // nothing was sent by the switch
    expect(box().value).toBe("my next question");
    expect(document.querySelector(".err")).toBeNull();
  });
  it("a_dismissed_band_returns_after_the_quota_dropped_below_the_threshold_and_rose_again", async () => {
    await launch();
    expect(document.querySelector(".qband")).not.toBeNull();
    (document.querySelector(".qx") as HTMLButtonElement).click();
    flushSync();
    expect(document.querySelector(".qband")).toBeNull();
    // Same window, same reset time: still dismissed while it stays high.
    handlers.quota(quota("codex", [win({ used_percent: 96 })]));
    await settle();
    expect(document.querySelector(".qband")).toBeNull();
    // It falls below the threshold (the band is gone anyway) ...
    handlers.quota(quota("codex", [win({ used_percent: 40 })]));
    await settle();
    expect(document.querySelector(".qband")).toBeNull();
    // ... and rises again: the band is back.
    handlers.quota(quota("codex", [win({ used_percent: 93 })]));
    await settle();
    expect(document.querySelector(".qband")).not.toBeNull();
  });
  it("unsaved_chat_only_changes_the_agent", async () => {
    await launch();
    expect(document.querySelector(".qband")!.textContent).toContain("Codex has used 94%");
    await chooseOther("Claude");
    expect(fake.switchAgent).not.toHaveBeenCalled();
    expect(fake.sendPrompt).not.toHaveBeenCalled();
    expect(document.querySelector(".empty")!.textContent).toContain("Claude");
  });
  it("busy_rejection_shows_busy_toast", async () => {
    await launch();
    const conv = await sendFirst();
    handlers.agent({ type: "turn_end", conv_id: conv, stop_reason: "end_turn" });
    await frame();
    fake.switchResult = "busy";
    await chooseOther("Claude");
    expect(document.querySelector(".toast")!.textContent).toContain("already has a reply in progress");
    expect(fake.sendPrompt).toHaveBeenCalledTimes(1);
  });
});

describe("sign-in prompts", () => {
  it("auth_required_card_has_sign_in_button", async () => {
    await launch();
    const conv = await sendFirst();
    handlers.agent({ type: "error", conv_id: conv, code: "auth_required", hint: "codex login" });
    await frame();
    const b = byText(".err button", "Sign in")!;
    expect(b).toBeDefined();
    b.click();
    await settle();
    expect(fake.login).toHaveBeenCalledWith("codex");
  });
  it("signed_in_after_login_does_not_resend", async () => {
    await launch();
    const conv = await sendFirst();
    handlers.agent({ type: "error", conv_id: conv, code: "auth_required" });
    await frame();
    byText(".err button", "Sign in")!.click();
    await settle();
    handlers.provider({ agent: "codex", auth_status: "signed_out", version: null, plan: null, login: "waiting" });
    await settle();
    expect(document.querySelector(".err")!.textContent).toContain("Waiting for sign-in");
    handlers.provider({ agent: "codex", auth_status: "signed_in", version: null, plan: null, login: "idle" });
    await settle();
    expect(document.querySelector(".err")!.textContent).toContain("Signed in, send your question again");
    expect(fake.sendPrompt).toHaveBeenCalledTimes(1);
  });
  it("picker_signed_out_has_sign_in_button", async () => {
    await launch();
    handlers.catalog({ ...fake.catalogs[1], status: "signed_out", models: [], fetched_at: 9_999_999_999 });
    await settle();
    (document.querySelector(".crow .chipbtn") as HTMLButtonElement).click();
    flushSync();
    expect(document.querySelector(".pnote code")).toBeNull();
    byText(".pnote button", "Sign in")!.click();
    await settle();
    expect(fake.login).toHaveBeenCalledWith("codex");
  });
  it("empty_chat_card_goes_when_the_status_says_signed_in_even_if_the_catalog_lags", async () => {
    fake.providers = [{ agent: "codex", auth_status: "signed_out", version: null, plan: null, login: "idle" }];
    await launch();
    handlers.catalog({ ...fake.catalogs[1], status: "signed_out", models: [], fetched_at: 9_999_999_999 });
    await settle();
    expect(document.querySelector(".empty")!.textContent).toContain("Codex is not signed in");
    handlers.provider({ agent: "codex", auth_status: "signed_in", version: null, plan: null, login: "idle" });
    await settle();
    expect(document.querySelector(".signcard")).toBeNull();
    expect(document.querySelector(".empty")!.textContent).not.toContain("not signed in");
  });
  it("signed_out_agent_on_an_empty_chat_shows_the_card", async () => {
    fake.providers = [{ agent: "codex", auth_status: "signed_out", version: null, plan: null, login: "idle" }];
    await launch();
    expect(document.querySelector(".empty")!.textContent).toContain("Codex is not signed in");
    byText(".empty button", "Sign in")!.click();
    await settle();
    expect(fake.login).toHaveBeenCalledWith("codex");
    expect(box()).not.toBeNull(); // the composer stays usable
  });
  it("a_red_ring_clears_at_its_reset_with_no_popover_open", async () => {
    await launch("codex");
    // The dock is on screen, nothing open: 100% used, resetting in a second.
    handlers.shown?.(undefined);
    const now = Math.floor(Date.now() / 1000);
    handlers.quota({ ...quota("codex", [win({ used_percent: 100, status: "rejected", resets_at: now + 1 })]), exhausted: true });
    await settle();
    const ring = () => document.querySelectorAll<HTMLElement>(".rings .ring")[1];
    expect(ring().textContent).toContain("!");
    document.querySelector<HTMLElement>(".qx")?.click(); // the band (it would run the clock) is dismissed
    await new Promise((r) => setTimeout(r, 2200));
    await settle();
    expect(ring().textContent).not.toContain("!");
  });
});
