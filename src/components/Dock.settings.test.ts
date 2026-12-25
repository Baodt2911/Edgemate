import { describe, it, expect, vi, beforeEach, afterEach, afterAll } from "vitest";
import { mount, unmount, flushSync, tick } from "svelte";
import catalogs from "./fixtures/catalogs.json";

// The dock with quota warnings, switching agent in the chat, and sign-in prompts, against a fake Rust side.
const handlers: Record<string, (p: unknown) => void> = {};
const hiddenListeners: ((p: unknown) => void)[] = [];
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
  hideDock: vi.fn(),
  glass: vi.fn(),
  glassMode: (): Promise<string> => Promise.resolve("image"),
  dockWidth: vi.fn(),
  setHotkey: vi.fn(),
  contextOf: vi.fn((..._a: unknown[]): Promise<unknown> => Promise.resolve(null)),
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
    setConfig: (p: Record<string, unknown>) => { config = { ...config, ...p }; return Promise.resolve(config); },
    onConfigUpdated: listen("config"),
    dockBounds: () => Promise.resolve({ min_width: 320, max_width: 960 }),
    setDockWidth: (w: number, c: boolean) => { (globalThis as { __dw?: (w: number, c: boolean) => void }).__dw?.(w, c); return Promise.resolve(w); },
    onDockDrag: listen("resizeDrag"),
    onDockResized: listen("resized"),
    chooseDefaultFolder: () => Promise.resolve(null),
    setAutostart: () => Promise.resolve(config),
    setHotkey: (...a: unknown[]) => { fake.setHotkey(...a); return Promise.resolve(config); },
    setLastAgent: (a: string) => { config = { ...config, last_agent: a }; return Promise.resolve(config); },
    setAgentChoice: () => Promise.resolve(config),
    hotkeyError: () => Promise.resolve(null),
    dockVisible: () => Promise.resolve(true),
    glassBackground: () => { fake.glass(); return Promise.resolve(null); },
    glassMode: () => fake.glassMode(),
    focusDock: () => Promise.resolve(),
    hideDock: () => { fake.hideDock(); return Promise.resolve(); },
    agentCatalog: (agent: string) => Promise.resolve(fake.catalogs.find((c) => c.agent === agent)),
    onCatalogUpdated: listen("catalog"),
    onDockShown: listen("shown"),
    // the dock and the resize handle both listen: every listener hears it
    onDockHidden: (f: (p: unknown) => void) => { hiddenListeners.push(f); handlers.hidden = (p) => hiddenListeners.forEach((l) => l(p)); return Promise.resolve(() => {}); },
    onWallpaperChanged: listen("wall"),
    onAgentEvent: listen("agent"),
    onOpenSettings: listen("settings"),
    onOpenChat: listen("openChat"),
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
    contextOf: (...a: unknown[]) => fake.contextOf(...a),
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

(globalThis as { __dw?: unknown }).__dw = (w: number, c: boolean) => fake.dockWidth(w, c);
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
  hiddenListeners.length = 0;
  fake.quotas = [quota("codex", [win()])];
  fake.providers = [];
  fake.catalogs = catalogs as typeof fake.catalogs;
  fake.switchResult = "ok";
  fake.glassMode = () => Promise.resolve("image");
  fake.sendPrompt.mockClear(); fake.hideDock.mockClear(); fake.glass.mockClear(); fake.dockWidth.mockClear(); fake.setHotkey.mockClear(); fake.switchAgent.mockClear(); fake.login.mockClear(); fake.cancelLogin.mockClear();
});

async function launch(agent = "codex", extra: Record<string, unknown> = {}) {
  config = { hotkey_toggle: "Ctrl+Alt+A", dock_width: 420, language: "en", default_agent: "agy", default_cwd: "/w", last_agent: agent, choices: {}, show_quota: true, hotkey_new_chat: "Ctrl+N", hotkey_model: "Ctrl+Shift+M", glass_opacity: 100, autostart: false, ...extra };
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

it("opening_settings_holds_the_keyboard_on_the_panel_not_on_a_button", async () => {
  await launch();
  handlers.settings(undefined);
  await settle();
  expect(document.activeElement).toBe(document.querySelector(".settings"));
});

const esc = () => { window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); flushSync(); };

describe("settings panel in the dock", () => {
  it("esc_closes_settings_not_the_dock", async () => {
    await launch();
    handlers.settings(undefined);
    await settle();
    expect(document.querySelector(".settings")).not.toBeNull();
    esc();
    expect(document.querySelector(".settings")).toBeNull();
    expect(fake.hideDock).not.toHaveBeenCalled();
    esc();
    expect(fake.hideDock).toHaveBeenCalledTimes(1);
  });
  it("opening_a_popover_closes_the_others", async () => {
    await launch();
    const ring = () => document.querySelector(".ring") as HTMLButtonElement;
    const menu = () => document.querySelector('button[aria-label="Menu"]') as HTMLButtonElement;
    const hist = () => document.querySelector('button[aria-label="Chat history"]') as HTMLButtonElement;
    ring().click(); flushSync();
    expect(document.querySelector(".rpop")).not.toBeNull();
    menu().click(); flushSync();
    expect(document.querySelector(".menu")).not.toBeNull();
    expect(document.querySelector(".rpop"), "the ring popover stays open under the menu").toBeNull();
    ring().click(); flushSync();
    expect(document.querySelector(".rpop")).not.toBeNull();
    expect(document.querySelector(".menu"), "the menu stays open under the ring popover").toBeNull();
    hist().click(); flushSync();
    expect(document.querySelector(".rpop"), "the ring popover stays open under the history").toBeNull();
    menu().click(); flushSync();
    expect(document.querySelector(".menu")).not.toBeNull();
    expect(document.querySelectorAll(".pickback").length, "history closed when the menu opened").toBe(0);
    // The model picker closes the others too.
    (document.querySelector(".chipbtn") as HTMLButtonElement).click(); flushSync();
    expect(document.querySelector(".menu")).toBeNull();
    ring().click(); flushSync();
    expect(document.querySelector(".rpop")).not.toBeNull();
    expect(document.querySelector(".picker"), "the picker stays open under the ring popover").toBeNull();
  });
  it("tray_open_settings_closes_popovers_and_opens_panel", async () => {
    await launch();
    (document.querySelector(".ring") as HTMLButtonElement).click();
    flushSync();
    expect(document.querySelector(".rpop")).not.toBeNull();
    handlers.settings(undefined);
    await settle();
    expect(document.querySelector(".rpop")).toBeNull();
    expect(document.querySelector(".menu")).toBeNull();
    expect(document.querySelector(".settings")).not.toBeNull();
  });
  it("menu_item_opens_the_panel", async () => {
    await launch();
    (document.querySelector('button[aria-label="Menu"]') as HTMLButtonElement).click();
    flushSync();
    byText(".menu button", "Settings")!.click();
    await settle();
    expect(document.querySelector(".settings")).not.toBeNull();
    expect(document.querySelector(".menu")).toBeNull();
  });
  it("a_late_context_read_does_not_overwrite_a_live_update", async () => {
    let answer!: (c: unknown) => void;
    fake.contextOf.mockImplementationOnce(() => new Promise((r) => { answer = r; }));
    await launch();
    const [id, agent] = fake.contextOf.mock.calls[0] as [string, string];
    const state = (used: number, at: number) => ({ conv_id: id, agent, used, window: 1000, compact_threshold: null, compacted: false, at });
    handlers.context(state(500, 2)); // the live push comes first
    await settle();
    expect((document.querySelector(".ring") as HTMLElement).textContent).toContain("50");
    answer(state(100, 1)); // the older stored reading arrives after it
    await settle();
    expect((document.querySelector(".ring") as HTMLElement).textContent).toContain("50");
  });
  it("app_start_uses_default_agent_not_last_agent", async () => {
    await launch("claude", { default_agent: "codex" });
    expect(document.querySelector(".empty")!.textContent).toContain("Codex");
  });
  it("config_updated_event_changes_the_language", async () => {
    await launch();
    handlers.config({ ...config, language: "vi" });
    await settle();
    expect(document.querySelector("textarea")!.getAttribute("placeholder")).toContain("Hỏi");
  });
  it("accent_follows_active_agent_and_settings_hides_chat_and_previews_glass", async () => {
    await launch("claude", { default_agent: "claude" });
    const dockEl = () => document.querySelector(".dock") as HTMLElement;
    expect(dockEl().style.getPropertyValue("--acc")).toBe("#d97757");
    (document.querySelector(".crow .chipbtn") as HTMLButtonElement).click();
    flushSync();
    byText(".picker .ag", "Codex")!.click();
    await settle();
    expect(dockEl().style.getPropertyValue("--acc")).toBe("#10a37f");

    handlers.settings(undefined);
    await settle();
    expect(dockEl().classList.contains("in-settings")).toBe(true);
    expect(dockEl().style.getPropertyValue("--ov")).toBe("0.460");

    const slider = document.querySelector("input.glass") as HTMLInputElement;
    slider.value = "0";
    slider.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    expect(dockEl().style.getPropertyValue("--ov")).toBe("1.000");

    esc();
    expect(document.querySelector(".settings")).toBeNull();
    expect(dockEl().classList.contains("in-settings")).toBe(false);
    expect(dockEl().style.getPropertyValue("--ov")).toBe("0.460");
  });
});

const key = (o: Record<string, unknown>) => {
  const e = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...o });
  document.body.dispatchEvent(e);
  flushSync();
  return e;
};
const CTRL_N = { code: "KeyN", key: "n", ctrlKey: true };
const CTRL_SHIFT_M = { code: "KeyM", key: "M", ctrlKey: true, shiftKey: true };
const typeAndSend = async () => {
  type("hello");
  (document.querySelector(".send") as HTMLButtonElement).click();
  await settle();
};

describe("in-dock hotkeys", () => {
  it("ctrl_n_opens_new_chat_when_focused", async () => {
    await launch();
    await typeAndSend();
    expect(document.querySelectorAll(".msg, .me").length).toBeGreaterThan(0);
    const e = key(CTRL_N);
    expect(e.defaultPrevented).toBe(true);
    expect(document.querySelector(".empty")).not.toBeNull();
  });
  it("ctrl_shift_m_opens_picker", async () => {
    await launch();
    key(CTRL_SHIFT_M);
    expect(document.querySelector(".picker")).not.toBeNull();
  });
  it("model_key_ignored_while_running", async () => {
    await launch();
    await typeAndSend();
    key(CTRL_SHIFT_M);
    expect(document.querySelector(".picker")).toBeNull();
  });
  it("hotkeys_ignored_while_recording_or_settings_open", async () => {
    await launch();
    handlers.settings(undefined);
    await settle();
    key(CTRL_SHIFT_M);
    expect(document.querySelector(".picker")).toBeNull();
    byText(".stabs button", "Shortcuts")!.click();
    flushSync();
    (document.querySelector("button.hkfield") as HTMLButtonElement).click();
    flushSync();
    key({ code: "KeyK", key: "k", ctrlKey: true });
    expect(fake.setHotkey).toHaveBeenCalledWith("toggle", "Ctrl+K");
  });
  it("escape_while_recording_does_not_close_settings", async () => {
    await launch();
    handlers.settings(undefined);
    await settle();
    byText(".stabs button", "Shortcuts")!.click();
    flushSync();
    (document.querySelector("button.hkfield") as HTMLButtonElement).click();
    flushSync();
    key({ code: "Escape", key: "Escape" });
    expect(document.querySelector(".settings")).not.toBeNull();
    expect(fake.hideDock).not.toHaveBeenCalled();
    esc(); // not recording any more: Esc now closes the panel
    expect(document.querySelector(".settings")).toBeNull();
  });
  it("dock_hidden_cancels_recording", async () => {
    await launch();
    handlers.settings(undefined);
    await settle();
    byText(".stabs button", "Shortcuts")!.click();
    flushSync();
    const f = () => document.querySelector("button.hkfield") as HTMLButtonElement;
    f().click(); flushSync();
    expect(f().textContent).toContain("Press");
    handlers.hidden(undefined);
    await settle();
    expect(f().textContent).not.toContain("Press");
  });
});

describe("dock width", () => {
  const handle = () => document.querySelector(".rhandle") as HTMLElement;
  const ptr = (el: Element, type: string, screenX: number) => {
    const e = new MouseEvent(type, { bubbles: true, cancelable: true, screenX });
    Object.defineProperty(e, "pointerId", { value: 1 });
    el.dispatchEvent(e);
    flushSync();
  };
  it("the_left_edge_handle_previews_then_commits_the_width", async () => {
    await launch();
    await settle();
    expect(handle()).not.toBeNull();
    handle().setPointerCapture = () => {};
    ptr(handle(), "pointerdown", 1500);
    ptr(handle(), "pointermove", 1450);
    expect(fake.dockWidth).toHaveBeenLastCalledWith(470, false);
    ptr(handle(), "pointerup", 1450);
    expect(fake.dockWidth).toHaveBeenLastCalledWith(470, true);
  });
  it("shows native resize feedback without issuing a second resize", async () => {
    await launch();
    await settle();
    handlers.resizeDrag([615, 200]);
    flushSync();
    expect(document.querySelector(".rlabel")?.textContent).toBe("615 px");
    handlers.resizeDrag("end");
    flushSync();
    expect(document.querySelector(".rlabel")).toBeNull();
    expect(fake.dockWidth).not.toHaveBeenCalled();
  });
  it("dock_resized_refreshes_the_glass", async () => {
    await launch();
    await settle();
    const before = fake.glass.mock.calls.length;
    handlers.resized(undefined);
    await settle();
    expect(fake.glass.mock.calls.length).toBe(before + 1);
  });
  it("native_glass_never_builds_the_wallpaper_copy", async () => {
    fake.glassMode = () => Promise.resolve("native");
    await launch();
    await settle();
    handlers.resized(undefined);
    handlers.shown(undefined);
    handlers.wall(undefined);
    await settle();
    expect(fake.glass).not.toHaveBeenCalled();
    expect(document.querySelector(".dock")?.classList.contains("native")).toBe(true);
  });
  it("image_glass_waits_for_the_mode_before_building_the_wallpaper_copy", async () => {
    let answer: (m: string) => void = () => {};
    fake.glassMode = () => new Promise((r) => (answer = r));
    await launch();
    handlers.resized(undefined);
    await settle();
    expect(fake.glass).not.toHaveBeenCalled();
    answer("image");
    await settle();
    expect(fake.glass).toHaveBeenCalled();
  });
  it("settings_slider_gets_the_bounds_from_rust", async () => {
    await launch();
    handlers.settings(undefined);
    await settle();
    const s = document.querySelector("input.dwidth") as HTMLInputElement;
    expect([s.min, s.max]).toEqual(["320", "960"]);
  });
});
