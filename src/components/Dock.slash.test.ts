import { describe, it, expect, vi, beforeEach, afterEach, afterAll } from "vitest";
import { mount, unmount, flushSync, tick } from "svelte";
import catalogs from "./fixtures/catalogs.json";

// The dock against a fake Rust side: first launch (no saved choices), catalogs still loading.
const handlers: Record<string, (p: unknown) => void> = {};
let config: Record<string, unknown>;
/** Replies the test hands out by hand, to choose the order async work ends in. */
function deferred<T>() {
  let resolve!: (v: T) => void, reject!: (e: unknown) => void;
  const promise = new Promise<T>((a, b) => { resolve = a; reject = b; });
  return { promise, resolve, reject };
}
const fake = {
  pastes: [] as ReturnType<typeof deferred<unknown>>[],
  drops: new Map<number, ReturnType<typeof deferred<unknown>>>(),
  sends: [] as ReturnType<typeof deferred<number>>[],
  importDrop: vi.fn(),
  sendPrompt: vi.fn(),
  closeConversation: vi.fn(),
  openCliTerminal: vi.fn(),
  terminalFails: false as false | string,
  login: vi.fn(),
  logout: vi.fn(),
  refreshProvider: vi.fn(),
  /** The dock has no provider status at all (a reply to /status or the sign-in card then reads it). */
  unread: false,
  refreshCatalog: vi.fn(),
  saved: [] as unknown[],
  answerApproval: vi.fn(),
};
vi.mock("#lib/api", async () => {
  const listen = (name: string) => (f: (p: unknown) => void) => { handlers[name] = f; return Promise.resolve(() => {}); };
  return {
    recoveryReady: async () => {},
    setDockCollapsed: async () => 52,
    dockCollapsed: () => Promise.resolve(false),
    beginRecovery: async () => ({epoch:1,snapshot:null}), saveRecovery: async (...a: unknown[]) => { fake.saved.push(a); return true; },
    getConfig: () => Promise.resolve(config),
    defaultHotkeys: () => Promise.resolve({ toggle: "Ctrl+Alt+A", new_chat: "Ctrl+N", model: "Ctrl+Shift+M" }),
    installHint: () => Promise.resolve({ command: null, url: null }),
    setConfig: (c: Record<string, unknown>) => { config = { ...config, ...c }; return Promise.resolve(config); },
    setLastAgent: (a: string) => { config = { ...config, last_agent: a }; return Promise.resolve(config); },
    setAgentChoice: (a: string, model: string, effort: string | null) => { config = { ...config, choices: { ...(config.choices as object), [a]: { model, effort } } }; return Promise.resolve(config); },
    contextOf: () => Promise.resolve(null),
    onContextUpdated: listen("context"),
    quotaState: (agent: string) => Promise.resolve({ agent, windows: [], exhausted: false, warning: false, plan: null, fetched_at: 0, source: "none" }),
    quotaStates: () => Promise.resolve([]),
    refreshQuota: (agent: string) => Promise.resolve({ agent, windows: [], exhausted: false, warning: false, plan: null, fetched_at: 0, source: "none" }),
    onQuotaUpdated: listen("quota"),
    onUpdateState: listen("update"),
    updateState: () => Promise.resolve({ state: "idle" }),
    checkUpdate: () => Promise.resolve({ state: "up_to_date" }),
    macPushStatus: () => Promise.resolve("unsupported"),
    openAccessibilitySettings: () => Promise.resolve(),
    installUpdate: () => Promise.resolve(),
    // Rust always reports every agent; the ones a test leaves out read as signed in.
    providerStatus: () => Promise.resolve(fake.unread ? [] : ["agy", "codex", "claude"].map((agent) => ({ agent, auth_status: "signed_in", version: null, plan: null, login: "idle" }))),
    refreshCatalog: (...a: unknown[]) => { fake.refreshCatalog(...a); return Promise.resolve(); },
    refreshProvider: (agent: string) => (fake.refreshProvider(agent), Promise.resolve({ agent, auth_status: "unknown", version: null, plan: null, login: "idle" })),
    onProviderUpdated: listen("provider"),
    login: (a: string) => { fake.login(a); return Promise.resolve(); },
    cancelLogin: () => Promise.resolve(),
    logout: (a: string) => { fake.logout(a); return Promise.resolve(); },
    setPermission: () => Promise.resolve(config),
    pendingApprovals: () => Promise.resolve([]),
    answerApproval: (...a: unknown[]) => fake.answerApproval(...a) ?? Promise.resolve(),
    openCliTerminal: (...a: unknown[]) => { fake.openCliTerminal(...a); return fake.terminalFails ? Promise.reject(fake.terminalFails) : Promise.resolve(); },
    hotkeyError: () => Promise.resolve(null),
    dockVisible: () => Promise.resolve(true),
    glassBackground: () => Promise.resolve(null),
    glassMode: () => Promise.resolve("image"),
    focusDock: () => Promise.resolve(),
    hideDock: () => Promise.resolve(),
    agentCatalog: (agent: string) => Promise.resolve({ agent, status: "loading", models: [], commands: [], skills: [], fetched_at: 0, cwd: "" }),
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
    listConversations: () => Promise.resolve([]),
    loadConversation: () => Promise.resolve(null),
    openConversation: () => Promise.resolve(),
    switchAgent: () => Promise.resolve(),
    setChoice: () => Promise.resolve(),
    imageData: () => Promise.resolve(""),
    closeConversation: (...a: unknown[]) => { fake.closeConversation(...a); return Promise.resolve(); },
    pasteImage: () => { const d = deferred<unknown>(); fake.pastes.push(d); return d.promise; },
    importDrop: (id: number, room: number) => { fake.importDrop(id, room); const d = deferred<unknown>(); fake.drops.set(id, d); return d.promise; },
    steerPrompt: () => Promise.resolve(),
    sendPrompt: (...a: unknown[]) => { fake.sendPrompt(...a); const d = deferred<number>(); fake.sends.push(d); return d.promise; },
    searchFiles: () => new Promise(() => {}),
    openLocalFile: () => Promise.resolve(),
    cancelPrompt: () => Promise.resolve(),
  };
});

// Browser APIs jsdom lacks (put back after these tests).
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

let dock: ReturnType<typeof mount> | null = null;
afterEach(() => {
  if (dock) unmount(dock); // its window listeners go with it
  dock = null;
  document.body.innerHTML = "";
});
beforeEach(() => {
  fake.unread = false;
  for (const k of Object.keys(handlers)) delete handlers[k];
  fake.pastes = [];
  fake.drops.clear();
  fake.sends = [];
  fake.importDrop.mockClear();
  fake.sendPrompt.mockClear();
  fake.closeConversation.mockClear();
  fake.answerApproval.mockClear();
  for (const f of [fake.openCliTerminal, fake.login, fake.logout, fake.refreshProvider, fake.refreshCatalog]) f.mockClear();
  fake.terminalFails = false;
  fake.saved = [];
});

async function firstLaunch(agent: string) {
  config = { hotkey_toggle: "Ctrl+Alt+A", dock_width: 420, language: "en", default_agent: agent, default_cwd: "/w", last_agent: agent, choices: {}, hotkey_new_chat: "Ctrl+N", hotkey_model: "Ctrl+Shift+M", glass_opacity: 100, show_quota: true, autostart: false };
  dock = mount(Dock, { target: document.body });
  await settle();
  for (const c of catalogs) handlers.catalog(c);
  await settle();
}

const ta = () => document.querySelector("textarea") as HTMLTextAreaElement;
async function command(text: string) {
  ta().focus();
  ta().value = text;
  ta().setSelectionRange(text.length, text.length);
  ta().dispatchEvent(new Event("input", { bubbles: true }));
  await settle();
  ta().dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })); // close the suggestions
  ta().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
  await settle();
}
const card = () => document.querySelector(".cmdcard");
const toastText = () => document.querySelector(".toast")?.textContent ?? "";

describe("dock / commands", () => {
  it("a dock command shows a card and sends nothing", async () => {
    await firstLaunch("claude");
    await command("/usage");
    expect(card()).not.toBeNull();
    expect(card()!.textContent).toContain("Not known yet");
    expect(fake.sendPrompt).not.toHaveBeenCalled();
    expect(document.querySelectorAll(".msg").length).toBe(0);
  });
  it("a card scrolls into view, wherever the reader was", async () => {
    await firstLaunch("claude");
    const log = document.querySelector(".chat") as HTMLElement;
    let top = 0;
    Object.defineProperty(log, "scrollHeight", { configurable: true, get: () => 2000 });
    Object.defineProperty(log, "clientHeight", { configurable: true, get: () => 300 });
    Object.defineProperty(log, "scrollTop", { configurable: true, get: () => top, set: (v: number) => { top = v; } });
    top = 0; // far up the transcript
    await command("/status");
    await new Promise((r) => setTimeout(r, 0));
    expect(top).toBe(2000);
  });
  it("a usage card follows the quota as it arrives", async () => {
    await firstLaunch("claude");
    await command("/usage");
    expect(card()!.textContent).toContain("Not known yet");
    handlers.quota({ agent: "claude", exhausted: false, warning: false, plan: null, fetched_at: 1, source: "live", windows: [{ id: "a", kind: "five_hour", window_mins: 300, bucket_name: null, used_percent: 37, resets_at: null, status: "ok", expired: false }] });
    await settle();
    expect(card()!.textContent).toContain("37%");
  });
  it("a message sent into the running answer closes the card", async () => {
    await firstLaunch("claude");
    await command("hi");
    await command("/usage");
    ta().value = "more";
    ta().dispatchEvent(new Event("input", { bubbles: true }));
    await settle();
    ta().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", ctrlKey: true, bubbles: true, cancelable: true }));
    await settle();
    expect(card()).toBeNull();
  });
  it("the dock getting focus back after a terminal re-reads that agent", async () => {
    await firstLaunch("claude");
    await command("/config");
    fake.refreshProvider.mockClear();
    window.dispatchEvent(new Event("focus"));
    await settle();
    expect(fake.refreshProvider).toHaveBeenCalledWith("claude");
  });
  it("/status reads the sign-in state when the dock does not have it yet", async () => {
    fake.unread = true;
    await firstLaunch("claude");
    fake.refreshProvider.mockClear();
    await command("/status");
    expect(fake.refreshProvider).toHaveBeenCalledWith("claude");
    await settle();
    expect(card()!.textContent).not.toContain("loading");
  });
  it("a dock command runs while an answer runs", async () => {
    await firstLaunch("claude");
    await command("hi");
    expect(fake.sendPrompt).toHaveBeenCalledTimes(1);
    await command("/status");
    expect(card()).not.toBeNull();
    expect(card()!.textContent).toContain("Claude");
    expect(fake.sendPrompt).toHaveBeenCalledTimes(1);
    expect(document.querySelector(".stopbtn, [aria-label='Stop']")).not.toBeNull();
  });
  it("the card goes away on close, on Escape and on the next send", async () => {
    await firstLaunch("claude");
    await command("/context");
    (card()!.querySelector(".cx") as HTMLButtonElement).click();
    await settle();
    expect(card()).toBeNull();
    await command("/context");
    ta().dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    await settle();
    expect(card()).toBeNull();
    await command("/context");
    await command("hello");
    expect(card()).toBeNull();
  });
  it("closing the card from its focused close button moves focus to the editor first", async () => {
    await firstLaunch("claude");
    await command("/usage");
    const x = card()!.querySelector(".cx") as HTMLButtonElement;
    x.focus();
    x.click();
    await settle();
    expect(card()).toBeNull();
    expect(document.activeElement).toBe(ta());
  });
  it("a queued send with the card's close button focused moves focus to the editor first", async () => {
    await firstLaunch("claude");
    await command("hi");
    fake.sends[0].resolve(1);
    await settle();
    await command("queued");
    await command("/usage");
    (card()!.querySelector(".cx") as HTMLButtonElement).focus();
    // WebKitGTK aborts when a focused element is removed: the editor must take the focus while the
    // card is still there (jsdom alone would just drop the focus to <body>).
    const cardThere: boolean[] = [];
    const focus = HTMLTextAreaElement.prototype.focus;
    HTMLTextAreaElement.prototype.focus = function (this: HTMLTextAreaElement, o?: FocusOptions) { cardThere.push(card() !== null); return focus.call(this, o); };
    try {
      handlers.agent({ type: "turn_end", conv_id: fake.sendPrompt.mock.calls[0][0], stop_reason: "end_turn" });
      await new Promise((r) => setTimeout(r, 50));
      await settle();
    } finally {
      HTMLTextAreaElement.prototype.focus = focus;
    }
    expect(fake.sendPrompt).toHaveBeenCalledTimes(2);
    expect(card()).toBeNull();
    expect(cardThere[0]).toBe(true);
  });
  it("a terminal command opens the agent's CLI and says what to type", async () => {
    await firstLaunch("claude");
    await command("/config");
    expect(fake.openCliTerminal).toHaveBeenCalledWith("claude", expect.any(String), null);
    expect(fake.sendPrompt).not.toHaveBeenCalled();
    expect(toastText()).toContain("Opened Claude in a terminal: type /config");
  });
  it("tier-3 failure toasts and gives the command back", async () => {
    await firstLaunch("claude");
    fake.terminalFails = "terminal_failed";
    await command("/doctor");
    expect(toastText()).toContain("Couldn't open a terminal");
    expect(ta().value).toBe("/doctor");
  });
  it("a missing CLI or folder says which", async () => {
    await firstLaunch("claude");
    fake.terminalFails = "not_found";
    await command("/doctor");
    expect(toastText()).toContain("The agent's CLI was not found");
    fake.terminalFails = "bad_folder";
    ta().value = "";
    await command("/config");
    expect(toastText()).toContain("The chat's folder no longer exists");
  });
  it("a refused send keeps the card", async () => {
    // Codex's catalog never arrives: a `$skill` send is refused until it does.
    config = { hotkey_toggle: "Ctrl+Alt+A", dock_width: 420, language: "en", default_agent: "codex", default_cwd: "/w", last_agent: "codex", choices: {}, hotkey_new_chat: "Ctrl+N", hotkey_model: "Ctrl+Shift+M", glass_opacity: 100, show_quota: true, autostart: false };
    dock = mount(Dock, { target: document.body });
    await settle();
    await command("/usage");
    expect(card()).not.toBeNull();
    // Typed and sent with Enter only (an Escape would close the card by itself).
    ta().value = "$x hi";
    ta().dispatchEvent(new Event("input", { bubbles: true }));
    await settle();
    ta().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
    await settle();
    expect(fake.sendPrompt).not.toHaveBeenCalled();
    expect(card()).not.toBeNull();
  });
  it("/login when already signed in only opens the Provider tab", async () => {
    await firstLaunch("claude");
    handlers.provider({ agent: "claude", auth_status: "signed_in", version: "2", plan: "team", login: "idle" });
    await settle();
    await command("/login");
    expect(fake.login).not.toHaveBeenCalled();
    expect(document.querySelector(".pcard")).not.toBeNull();
  });
  it("after the terminal, the next show re-reads the provider and the catalog", async () => {
    await firstLaunch("claude");
    await command("/config");
    fake.refreshProvider.mockClear();
    handlers.shown(undefined);
    await settle();
    expect(fake.refreshProvider).toHaveBeenCalledWith("claude");
    expect(fake.refreshCatalog).toHaveBeenCalledWith("claude", null);
    fake.refreshCatalog.mockClear();
    handlers.shown(undefined);
    await settle();
    expect(fake.refreshCatalog).not.toHaveBeenCalled();
  });
  it("login and logout go through the Provider tab", async () => {
    fake.unread = true;
    await firstLaunch("claude");
    await command("/login");
    expect(fake.login).toHaveBeenCalledWith("claude");
    expect(document.querySelector(".pcard")).not.toBeNull();
    (document.querySelector(".settings") as HTMLElement).dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    await settle();
    await command("/logout");
    expect(document.querySelector(".pcard[data-agent='claude'] .yes")).not.toBeNull();
    expect(fake.logout).not.toHaveBeenCalled();
  });
  it("recovery keeps the draft, not the card", async () => {
    await firstLaunch("claude");
    await command("/usage");
    await command("/nope");
    await new Promise((r) => setTimeout(r, 50));
    await settle();
    const last = JSON.stringify(fake.saved.at(-1) ?? null);
    expect(last).toContain("/nope");
    expect(last).not.toContain("Not known yet");
  });
});

describe("dock / permission requests", () => {
  async function asking() {
    await firstLaunch("claude");
    await command("hi");
    const conv = fake.sendPrompt.mock.calls[0][0] as string;
    handlers.agent({ type: "approval", conv_id: conv, id: "a1", kind: "command", title: "rm -rf build", always: true, once: true });
    await new Promise((r) => setTimeout(r, 50));
    await settle();
    return conv;
  }
  it("a request shows a card in the running answer, answered through Rust", async () => {
    const conv = await asking();
    expect(document.querySelector(".ap-card")).not.toBeNull();
    (document.querySelector(".ap-card .ap-deny") as HTMLButtonElement).click();
    await settle();
    expect(fake.answerApproval).toHaveBeenCalledWith(conv, "a1", "deny");
    handlers.agent({ type: "approval_done", conv_id: conv, id: "a1" });
    await new Promise((r) => setTimeout(r, 50));
    await settle();
    expect(document.querySelector(".ap-card")).toBeNull();
  });
  it("a permission card scrolls into view, wherever the reader was", async () => {
    await firstLaunch("claude");
    await command("hi");
    const conv = fake.sendPrompt.mock.calls[0][0] as string;
    const log = document.querySelector(".chat") as HTMLElement;
    let top = 0;
    Object.defineProperty(log, "scrollHeight", { configurable: true, get: () => 3000 });
    Object.defineProperty(log, "clientHeight", { configurable: true, get: () => 300 });
    Object.defineProperty(log, "scrollTop", { configurable: true, get: () => top, set: (v: number) => { top = v; } });
    top = 0; // far up the transcript
    handlers.agent({ type: "approval", conv_id: conv, id: "a9", kind: "command", title: "ls", always: false, once: true });
    await new Promise((r) => setTimeout(r, 50));
    await settle();
    expect(top).toBe(3000);
  });
  it("answering from a focused button hands the focus to the editor before the button is disabled", async () => {
    await asking();
    const b = document.querySelector(".ap-card .ap-once") as HTMLButtonElement;
    b.focus();
    b.click();
    await settle();
    expect(document.activeElement).toBe(ta());
  });
  it("a refused answer gives the buttons back", async () => {
    const conv = await asking();
    fake.answerApproval.mockImplementationOnce(() => Promise.reject("bad_request"));
    (document.querySelector(".ap-card .ap-once") as HTMLButtonElement).click();
    await settle();
    expect((document.querySelector(".ap-card .ap-once") as HTMLButtonElement).disabled).toBe(false);
    void conv;
  });
  it("a waiting card survives hide and show", async () => {
    await asking();
    handlers.hidden(undefined);
    await settle();
    handlers.shown(undefined);
    await settle();
    expect(document.querySelector(".ap-card")).not.toBeNull();
  });
  it("a card going away with its button focused hands the focus to the editor first", async () => {
    const conv = await asking();
    (document.querySelector(".ap-card .ap-once") as HTMLButtonElement).focus();
    const cardThere: boolean[] = [];
    const focus = HTMLTextAreaElement.prototype.focus;
    HTMLTextAreaElement.prototype.focus = function (this: HTMLTextAreaElement, o?: FocusOptions) { cardThere.push(document.querySelector(".ap-card") !== null); return focus.call(this, o); };
    try {
      handlers.agent({ type: "approval_done", conv_id: conv, id: "a1" });
      await new Promise((r) => setTimeout(r, 50));
      await settle();
    } finally {
      HTMLTextAreaElement.prototype.focus = focus;
    }
    expect(document.querySelector(".ap-card")).toBeNull();
    expect(cardThere[0]).toBe(true);
  });
});
