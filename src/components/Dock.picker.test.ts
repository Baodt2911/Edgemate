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
  /** Provider statuses at start-up and what each "Check again" read returns. */
  providers: [] as { agent: string; auth_status: string }[],
  reread: {} as Record<string, string>,
  /** When set, provider reads (snapshot and refresh) wait for the test. */
  snapshot: null as ReturnType<typeof deferred<unknown>> | null,
  holdReads: null as ReturnType<typeof deferred<void>> | null,
  refreshCatalog: vi.fn(),
  /** When set, the config read waits for the test. */
  configGate: null as ReturnType<typeof deferred<void>> | null,
  /** What the recovery lease hands back at start-up. */
  lease: { epoch: 1, snapshot: null as unknown },
  /** Saved chats: the list and what each loads. */
  convs: [] as { id: string; agent: string }[],
};
vi.mock("#lib/api", async () => {
  const listen = (name: string) => (f: (p: unknown) => void) => { handlers[name] = f; return Promise.resolve(() => {}); };
  return {
    recoveryReady: async () => {},
    setDockCollapsed: async () => 52,
    dockCollapsed: () => Promise.resolve(false),
    beginRecovery: async () => fake.lease, saveRecovery: async () => true,
    getConfig: () => (fake.configGate ? fake.configGate.promise.then(() => config) : Promise.resolve(config)),
    defaultHotkeys: () => Promise.resolve({ toggle: "Ctrl+Alt+A", new_chat: "Ctrl+N", model: "Ctrl+Shift+M" }),
    installHint: (agent: string) => Promise.resolve(agent === "agy" ? { command: null, url: "https://antigravity.google/product/antigravity-cli" } : { command: `npm install -g ${agent}-cli`, url: null }),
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
    providerStatus: () => {
      const list = fake.providers.map((p) => ({ version: null, plan: null, login: "idle", ...p }));
      return fake.snapshot ? fake.snapshot.promise.then(() => list) : Promise.resolve(list);
    },
    refreshProvider: async (agent: string) => {
      if (fake.holdReads) await fake.holdReads.promise;
      return { agent, auth_status: fake.reread[agent] ?? "unknown", version: null, plan: null, login: "idle" };
    },
    refreshCatalog: (...a: unknown[]) => { fake.refreshCatalog(...a); return Promise.resolve(); },
    onProviderUpdated: listen("provider"),
    login: () => Promise.resolve(),
    cancelLogin: () => Promise.resolve(),
    logout: () => Promise.resolve(),
    setPermission: () => Promise.resolve(config),
    pendingApprovals: () => Promise.resolve([]),
    answerApproval: () => Promise.resolve(),
    openCliTerminal: () => Promise.resolve(),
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
    listConversations: () => Promise.resolve(fake.convs.map((c) => ({ id: c.id, title: "old " + c.agent, updated_at: 1, agent: c.agent, running: false, unread: false }))),
    loadConversation: (id: string) => {
      const c = fake.convs.find((x) => x.id === id);
      return Promise.resolve(c ? { id, title: "old " + c.agent, folder: "/w", running: false, choice: { agent: c.agent, model: null, effort: null }, messages: [{ seq: 1, role: "user", text: "old question", agent: null, model: null, status: "done", images: [], tools: [] }] } : null);
    },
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
  for (const k of Object.keys(handlers)) delete handlers[k];
  fake.pastes = [];
  fake.drops.clear();
  fake.sends = [];
  fake.importDrop.mockClear();
  fake.sendPrompt.mockClear();
  fake.closeConversation.mockClear();
  fake.providers = ["agy", "codex", "claude"].map((agent) => ({ agent, auth_status: "signed_in" }));
  fake.reread = {};
  fake.snapshot = null;
  fake.holdReads = null;
  fake.refreshCatalog.mockClear();
  fake.configGate = null;
  fake.lease = { epoch: 1, snapshot: null };
  fake.convs = [];
});

async function firstLaunch(agent: string) {
  config = { hotkey_toggle: "Ctrl+Alt+A", dock_width: 420, language: "en", default_agent: agent, default_cwd: "/w", last_agent: agent, choices: {}, hotkey_new_chat: "Ctrl+N", hotkey_model: "Ctrl+Shift+M", glass_opacity: 100, show_quota: true, autostart: false };
  dock = mount(Dock, { target: document.body });
  await settle();
  for (const c of catalogs) handlers.catalog(c);
  await settle();
}

function chip(): string {
  return (document.querySelector(".crow .chipbtn") as HTMLElement).textContent!.trim();
}

function openPicker() {
  (document.querySelector(".crow .chipbtn") as HTMLButtonElement).click();
  flushSync();
}

describe("thinking level on first launch", () => {
  for (const [agent, model, level] of [["codex", "GPT-6.2-Sol", "medium"], ["agy", "Gemini 4 Neon", "high"], ["claude", "Default (recommended)", "high"]]) {
    it(`${agent}: the chip and the picker show the default level`, async () => {
      await firstLaunch(agent);
      expect(chip()).toBe(`${model} · ${level}`);
      openPicker();
      expect(document.querySelector(".seg button.on")?.textContent).toBe(level);
    });
  }
  it("picking another model selects that model's default level", async () => {
    await firstLaunch("codex");
    openPicker();
    const astra = [...document.querySelectorAll(".mo")].find((m) => m.textContent?.includes("GPT-6.3-Astra")) as HTMLElement;
    astra.click();
    await settle();
    expect(chip()).toBe("GPT-6.3-Astra · low");
  });
});

const box = () => document.querySelector("textarea") as HTMLTextAreaElement;
function type(v: string, caret = v.length) {
  const ta = box();
  ta.value = v;
  ta.setSelectionRange(caret, caret);
  ta.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}
function caret(n: number) { box().setSelectionRange(n, n); }
function enter() { box().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })); flushSync(); }
function pasteNative() { box().dispatchEvent(new Event("paste", { bubbles: true, cancelable: true })); flushSync(); }
const shown = () => [...document.querySelectorAll(".atts .att img")].map((i) => i.getAttribute("src"));
const file = (n: string) => ({ path: "/d/" + n + ".png", url: "data:" + n, error: null });

describe("images still being read", () => {
  it("a paste blocks Send until it is read, and lands where it was pasted", async () => {
    await firstLaunch("codex");
    type("hello world", 5);
    pasteNative();
    enter();
    expect(fake.sendPrompt).not.toHaveBeenCalled();
    expect(document.body.textContent).toContain("Images are still being saved");
    fake.pastes[0].resolve(file("a"));
    await settle();
    expect(shown()).toEqual(["data:a"]);
    enter();
    await settle();
    expect(fake.sendPrompt).toHaveBeenCalledTimes(1);
    const [, , text, , opts] = fake.sendPrompt.mock.calls[0] as [string, string, string, string, { images: string[] }];
    expect(text).toBe("hello[Image #1]  world");
    expect(opts.images).toEqual(["/d/a.png"]);
  });
  it("two drops keep the places they were dropped at, whichever ends first", async () => {
    await firstLaunch("codex");
    type("x");
    handlers.dropping({ id: 1, count: 1 });
    await settle();
    caret(0);
    handlers.dropping({ id: 2, count: 2 });
    await settle();
    expect(fake.importDrop.mock.calls).toEqual([[1, 1], [2, 2]]);
    fake.drops.get(2)!.resolve({ files: [file("b1"), file("b2")], overflow: 0 });
    await settle();
    fake.drops.get(1)!.resolve({ files: [file("a")], overflow: 0 });
    await settle();
    expect(shown()).toEqual(["data:b1", "data:b2", "data:a"]);
  });
  it("a drop takes only the room left, and a full draft takes none", async () => {
    await firstLaunch("codex");
    handlers.dropping({ id: 5, count: 15 });
    await settle();
    handlers.dropping({ id: 6, count: 1 });
    await settle();
    expect(fake.importDrop.mock.calls).toEqual([[5, 10], [6, 0]]);
    fake.drops.get(6)!.resolve({ files: [], overflow: 1 });
    await settle();
    expect(document.body.textContent).toContain("Up to 10 images");
  });
  it("a dropped folder is mentioned in the message and a file outside the folder by its full path", async () => {
    await firstLaunch("codex");
    type("look at");
    handlers.dropping({ id: 7, count: 2 });
    await settle();
    fake.drops.get(7)!.resolve({ files: [{ path: null, url: null, error: null, reference: { path: "/srv/app/src", dir: true } }, { path: null, url: null, error: null, reference: { path: "/srv/my notes.txt", dir: false } }], overflow: 0 });
    await settle();
    expect(box().value).toBe('look at @/srv/app/src/ @"/srv/my notes.txt" ');
    expect(document.body.textContent).not.toContain("Only PNG");
  });
  it("a mention lands where the drop happened, not after the words typed meanwhile", async () => {
    await firstLaunch("codex");
    type("see now", 3);
    handlers.dropping({ id: 10, count: 1 });
    await settle();
    type(box().value + " and more", 3);
    fake.drops.get(10)!.resolve({ files: [{ path: null, url: null, error: null, reference: { path: "/srv/x", dir: true } }], overflow: 0 });
    await settle();
    expect(box().value.startsWith("see @/srv/x/ ")).toBe(true);
    expect(box().value.endsWith("now and more")).toBe(true);
  });
  it("a folder is still mentioned when the draft holds no more images", async () => {
    await firstLaunch("codex");
    handlers.dropping({ id: 8, count: 11 });
    await settle();
    handlers.dropping({ id: 9, count: 1 });
    await settle();
    fake.drops.get(9)!.resolve({ files: [{ path: null, url: null, error: null, reference: { path: "/srv/app", dir: true } }], overflow: 0 });
    await settle();
    expect(box().value).toContain("@/srv/app/ ");
  });
  it("an image whose place was deleted is not attached", async () => {
    await firstLaunch("codex");
    pasteNative();
    type("");
    fake.pastes[0].resolve(file("a"));
    await settle();
    expect(shown()).toEqual([]);
  });
});

describe("suggestions", () => {
  it("a command list replaced by a file search cannot be picked", async () => {
    await firstLaunch("codex");
    type("/new");
    await settle();
    type("@");
    await Promise.resolve();
    enter();
    await settle();
    expect(fake.closeConversation).not.toHaveBeenCalled();
  });
});

describe("refused sends", () => {
  it("a missing image gives the draft back with its own message", async () => {
    await firstLaunch("codex");
    type("hi");
    enter();
    fake.sends[0].reject("bad_attachment");
    await settle();
    expect(box().value).toBe("hi");
    expect(document.querySelectorAll(".msg.me").length).toBe(0);
    expect(document.body.textContent).toContain("could not be found");
  });
  it("a late refusal never overwrites what was typed since", async () => {
    await firstLaunch("codex");
    type("hi");
    enter();
    type("newer");
    fake.sends[0].reject("busy");
    await settle();
    // Both stay: the refused text first, then what was typed since (nothing is overwritten).
    expect(box().value).toBe("hi\n\nnewer");
    expect(document.querySelectorAll(".msg.me").length).toBe(0);
  });
});

describe("sent message", () => {
  it("a typed [Image #1] stays text; only the pasted image shows as a preview", async () => {
    await firstLaunch("codex");
    type("[Image #1] ");
    pasteNative();
    fake.pastes[0].resolve(file("a"));
    await settle();
    enter();
    await settle();
    expect(fake.sendPrompt.mock.calls[0][2]).toBe("[Image #1] [Image #1]");
    expect(document.querySelectorAll(".msg.me .itok").length).toBe(1);
  });
});

describe("chip", () => {
  it("the level has its own part that never shrinks, and the full label is in the title", async () => {
    await firstLaunch("claude");
    const btn = document.querySelector(".crow .chipbtn") as HTMLElement;
    expect(btn.querySelector(".nm")?.textContent).toBe("Default (recommended)");
    expect(btn.querySelector(".lv")?.textContent).toBe(" · high");
    expect(btn.title).toContain("Default (recommended) · high");
  });
});

/** The user picks an agent in the picker (even the one already shown), so the dock keeps it. */
async function chooseAgent(name: string) {
  openPicker();
  [...document.querySelectorAll<HTMLButtonElement>("button.ag")].find((b) => b.textContent!.includes(name))!.click();
  await settle();
  if (document.querySelector(".crow .chipbtn[aria-expanded=true]")) openPicker();
}

describe("first launch without any agent CLI", () => {
  const none = () => ["claude", "codex", "agy"].map((agent) => ({ agent, auth_status: "not_found" }));

  it("the empty chat welcomes with how to install each agent; Check again finds one, the welcome goes and the focus lands in the composer", async () => {
    fake.providers = none();
    await firstLaunch("claude");
    const w = document.querySelector<HTMLElement>(".welcome")!;
    expect(w.querySelector("h2")!.textContent).toBe("Welcome to Edgemate");
    expect([...w.querySelectorAll<HTMLElement>(".wl-agent")].map((r) => r.dataset.agent)).toEqual(["claude", "codex", "agy"]);
    expect(w.textContent).toContain("npm install -g claude-cli");
    expect(w.textContent).toContain("https://antigravity.google/product/antigravity-cli");
    // No "New chat with Claude" line over a welcome.
    expect(document.querySelector(".empty .agico.big")).toBeNull();

    fake.reread = { claude: "signed_in", codex: "not_found", agy: "not_found" };
    const check = w.querySelector<HTMLButtonElement>("button.wl-check")!;
    check.focus();
    check.click();
    await settle();
    expect(document.querySelector(".welcome")).toBeNull();
    expect(document.activeElement).toBe(document.querySelector(".dock textarea"));
    // The picker learns of the found CLIs: each catalog is read again, in the chat's folder.
    expect(fake.refreshCatalog.mock.calls.map((c) => c[0]).sort()).toEqual(["agy", "claude", "codex"]);
    expect(fake.refreshCatalog.mock.calls.every((c) => c[1] === "/w")).toBe(true);
  });

  it("a read in progress keeps the welcome (no blink); until every agent was read only the chosen agent's own card can show", async () => {
    fake.providers = [{ agent: "claude", auth_status: "not_found" }, { agent: "codex", auth_status: "loading" }, { agent: "agy", auth_status: "not_found" }];
    await firstLaunch("claude");
    // Codex not read yet: the start choice is still open, so no card shows (it would flash and go).
    expect(document.querySelector(".welcome")).toBeNull();
    handlers.provider({ agent: "codex", auth_status: "not_found", version: null, plan: null, login: "idle" });
    await settle();
    expect(document.querySelector(".welcome h2")!.textContent).toBe("Welcome to Edgemate");
    handlers.provider({ agent: "claude", auth_status: "loading", version: null, plan: null, login: "idle" });
    await settle();
    expect(document.querySelector(".welcome h2")!.textContent).toBe("Welcome to Edgemate");
  });

  it("another agent installed: the chosen agent's missing CLI gets its own card; a found one gets none", async () => {
    fake.providers = [{ agent: "claude", auth_status: "signed_in" }, { agent: "codex", auth_status: "not_found" }, { agent: "agy", auth_status: "not_found" }];
    await firstLaunch("codex");
    await chooseAgent("Codex");
    expect(document.querySelector(".welcome h2")!.textContent).toBe("Codex was not found on this computer");
    expect(document.querySelector(".empty .agico.big")).not.toBeNull();
    expect(document.querySelector(".welcome code")!.textContent).toBe("npm install -g codex-cli");
    unmount(dock!);
    dock = null;
    document.body.innerHTML = "";
    await firstLaunch("claude");
    expect(document.querySelector(".welcome")).toBeNull();
  });

  const ev = (agent: string, auth_status: string) => handlers.provider({ agent, auth_status, version: null, plan: null, login: "idle" });

  it("a fresh start: every status loading, then the start-up reads say not found, and the welcome comes", async () => {
    fake.providers = ["claude", "codex", "agy"].map((agent) => ({ agent, auth_status: "loading" }));
    await firstLaunch("claude");
    expect(document.querySelector(".welcome")).toBeNull();
    for (const a of ["agy", "codex", "claude"]) ev(a, "not_found");
    await settle();
    expect(document.querySelector(".welcome h2")!.textContent).toBe("Welcome to Edgemate");
  });

  it("a start-up snapshot that answers after the status events never puts back the older state", async () => {
    // The snapshot was taken while nothing was found; Claude's newer event says it is there.
    fake.providers = none();
    fake.snapshot = deferred<unknown>();
    await firstLaunch("claude");
    ev("claude", "signed_in");
    for (const a of ["agy", "codex"]) ev(a, "not_found");
    await settle();
    fake.snapshot.resolve(undefined);
    await settle();
    expect(document.querySelector(".welcome")).toBeNull();
  });

  it("a focused install row that goes (its CLI found) hands the focus to the composer; the card stays for the chosen agent", async () => {
    fake.providers = none();
    await firstLaunch("codex");
    await chooseAgent("Codex");
    const claudeCopy = document.querySelector<HTMLButtonElement>('.wl-agent[data-agent="claude"] button.hintcmd')!;
    claudeCopy.focus();
    fake.reread = { claude: "signed_in", codex: "not_found", agy: "not_found" };
    document.querySelector<HTMLButtonElement>("button.wl-check")!.click();
    await settle();
    expect(document.querySelector(".welcome h2")!.textContent).toBe("Codex was not found on this computer");
    expect(document.activeElement).toBe(document.querySelector(".dock textarea"));
  });

  it("a focused Check again keeps the focus while the card stays", async () => {
    fake.providers = none();
    await firstLaunch("codex");
    await chooseAgent("Codex");
    const check = document.querySelector<HTMLButtonElement>("button.wl-check")!;
    check.focus();
    fake.reread = { claude: "signed_in", codex: "not_found", agy: "not_found" };
    check.click();
    await settle();
    expect(document.activeElement).toBe(document.querySelector("button.wl-check"));
    expect(document.activeElement!.isConnected).toBe(true);
  });

  it("Check again reads the catalogs in the folder of the chat it was pressed in, and an unmount while it reads is harmless", async () => {
    fake.providers = none();
    await firstLaunch("claude");
    fake.holdReads = deferred<void>();
    document.querySelector<HTMLButtonElement>("button.wl-check")!.click();
    await settle();
    expect(document.querySelector("button.wl-check")!.textContent).toBe("Checking…");
    expect(fake.refreshCatalog.mock.calls.map((c) => c[1])).toEqual(["/w", "/w", "/w"]);
    unmount(dock!);
    dock = null;
    fake.reread = { claude: "signed_in" };
    fake.holdReads.resolve();
    await settle();
    expect(document.querySelector(".welcome")).toBeNull();
  });
});

describe("start agent", () => {
  const prov = (agent: string, auth_status: string) => ({ agent, auth_status, version: null, plan: null, login: "idle" });
  const loading = () => ["agy", "codex", "claude"].map((agent) => ({ agent, auth_status: "loading" }));
  const allIn = () => ["agy", "codex", "claude"].map((agent) => ({ agent, auth_status: "signed_in" }));
  const emptyText = () => document.querySelector(".empty")!.textContent!;
  /** One event per render, as the app delivers them: the screen is read between them. */
  async function deliver(...list: [string, string][]) {
    for (const [a, st] of list) { handlers.provider(prov(a, st)); await settle(); }
  }
  const sentAgent = () => (fake.sendPrompt.mock.calls.at(-1) as unknown[])[1];
  const picker = (name: string) => [...document.querySelectorAll<HTMLButtonElement>("button.ag")].find((b) => b.textContent!.includes(name))!;

  it("starts on the installed agent once the start-up reads say the default is missing, with no card in between", async () => {
    fake.providers = loading();
    await firstLaunch("agy");
    expect(chip()).toContain("Gemini");
    expect(document.querySelector(".welcome")).toBeNull();
    for (const step of [["agy", "not_found"], ["codex", "not_found"]] as [string, string][]) {
      await deliver(step);
      expect(document.querySelector(".welcome")).toBeNull(); // no "Antigravity was not found" flash
      expect(chip()).toContain("Gemini");
    }
    await deliver(["claude", "signed_in"]);
    expect(document.querySelector(".welcome")).toBeNull();
    expect(emptyText()).toContain("Claude");
    expect(config.default_agent).toBe("agy");
    expect(config.last_agent).toBe("agy");
  });
  it("prefers a signed-in agent to a signed-out one", async () => {
    fake.providers = loading();
    await firstLaunch("agy");
    await deliver(["agy", "not_found"], ["claude", "signed_out"], ["codex", "signed_in"]);
    expect(emptyText()).toContain("Codex");
  });
  it("a missing agent the user picked stays picked", async () => {
    fake.providers = loading();
    await firstLaunch("claude");
    openPicker();
    picker("Antigravity").click();
    await settle();
    expect(chip()).toContain("Gemini");
    await deliver(["agy", "not_found"], ["codex", "not_found"], ["claude", "signed_in"]);
    expect(chip()).toContain("Gemini");
    expect(document.querySelector(".welcome h2")!.textContent).toBe("Antigravity was not found on this computer");
  });
  it("a typed draft is never moved to another agent, and its first send waits for the user to pick", async () => {
    fake.providers = loading();
    await firstLaunch("agy");
    type("half a thought");
    await deliver(["agy", "not_found"], ["codex", "not_found"], ["claude", "signed_in"]);
    expect(chip()).toContain("Gemini");
    enter();
    await settle();
    expect(fake.sendPrompt).not.toHaveBeenCalled();
    expect(document.body.textContent).toContain("is not ready here");
    openPicker();
    picker("Claude").click();
    await settle();
    enter();
    await settle();
    expect(sentAgent()).toBe("claude");
  });
  it("the first send waits while the start-up reads are pending, then goes to the agent the rule picked", async () => {
    fake.providers = loading();
    await firstLaunch("agy");
    type("hello");
    enter();
    await settle();
    expect(fake.sendPrompt).not.toHaveBeenCalled();
    expect(document.body.textContent).toContain("Checking which agents are installed");
    await deliver(["agy", "not_found"], ["codex", "not_found"], ["claude", "signed_in"]);
    // The draft was typed under agy: the destination is not changed silently, so a send is refused once more.
    enter();
    await settle();
    expect(fake.sendPrompt).not.toHaveBeenCalled();
  });
  it("an empty composer sends to the installed agent, never to the missing default", async () => {
    fake.providers = loading();
    await firstLaunch("agy");
    await deliver(["agy", "not_found"], ["codex", "not_found"], ["claude", "signed_in"]);
    type("hello");
    enter();
    await settle();
    expect(sentAgent()).toBe("claude");
  });
  it("never changes the agent of a chat with messages", async () => {
    fake.providers = allIn();
    await firstLaunch("agy");
    type("hello");
    enter();
    await settle();
    expect(fake.sendPrompt).toHaveBeenCalledTimes(1);
    await deliver(["agy", "not_found"], ["codex", "not_found"], ["claude", "signed_in"]);
    expect(chip()).toContain("Gemini");
  });
  it("once settled the choice is frozen: a CLI that appears later does not move the chat", async () => {
    fake.providers = loading();
    await firstLaunch("agy");
    await deliver(["agy", "not_found"], ["codex", "not_found"], ["claude", "signed_in"]);
    expect(emptyText()).toContain("Claude");
    await deliver(["agy", "signed_in"]);
    expect(emptyText()).toContain("Claude");
  });
  it("no CLI installed: stays on the default with the three-agent welcome", async () => {
    fake.providers = loading();
    await firstLaunch("agy");
    await deliver(["agy", "not_found"], ["codex", "not_found"], ["claude", "not_found"]);
    expect(document.querySelector(".welcome h2")!.textContent).toBe("Welcome to Edgemate");
    expect(chip()).toContain("Gemini");
  });
  it("a missing default gives way to the last agent when it is signed in", async () => {
    fake.providers = loading();
    config = { hotkey_toggle: "Ctrl+Alt+A", dock_width: 420, language: "en", default_agent: "agy", default_cwd: "/w", last_agent: "codex", choices: {}, hotkey_new_chat: "Ctrl+N", hotkey_model: "Ctrl+Shift+M", glass_opacity: 100, show_quota: true, autostart: false };
    dock = mount(Dock, { target: document.body });
    await settle();
    for (const c of catalogs) handlers.catalog(c);
    await deliver(["agy", "not_found"], ["claude", "signed_in"], ["codex", "signed_in"]);
    expect(chip()).toContain("GPT");
  });
  it("a late config read does not override a pick or a draft", async () => {
    for (const how of ["pick", "draft"]) {
      fake.providers = allIn();
      fake.configGate = deferred<void>();
      config = { hotkey_toggle: "Ctrl+Alt+A", dock_width: 420, language: "en", default_agent: "claude", default_cwd: "/w", last_agent: "claude", choices: {}, hotkey_new_chat: "Ctrl+N", hotkey_model: "Ctrl+Shift+M", glass_opacity: 100, show_quota: true, autostart: false };
      dock = mount(Dock, { target: document.body });
      await settle();
      for (const c of catalogs) handlers.catalog(c);
      if (how === "draft") type("typing");
      else { openPicker(); picker("Codex")?.click(); }
      await settle();
      fake.configGate.resolve();
      await settle();
      if (!document.querySelector(".picker")) openPicker();
      expect(document.querySelector(".picker .ag.on")!.textContent).toContain(how === "draft" ? "Antigravity" : "Codex");
      unmount(dock!); dock = null; document.body.innerHTML = "";
      for (const k of Object.keys(handlers)) delete handlers[k];
    }
  });
  it("New chat after a saved chat on a missing agent starts on an installed one", async () => {
    fake.providers = allIn();
    fake.convs = [{ id: "c-old", agent: "agy" }];
    await firstLaunch("claude");
    await deliver(["agy", "not_found"], ["codex", "not_found"], ["claude", "signed_in"]);
    type("first");
    enter(); // the unsent slot is used up: New chat will need a fresh id
    await settle();
    expect(sentAgent()).toBe("claude");
    document.querySelector<HTMLButtonElement>('button[aria-label="Chat history"]')!.click();
    await settle();
    document.querySelector<HTMLButtonElement>(".hist .row .open")!.click();
    await settle();
    expect(chip()).toContain("Gemini"); // the saved chat keeps its agent
    document.querySelector<HTMLButtonElement>('button[aria-label="New chat"]')!.click();
    await settle();
    expect(chip()).not.toContain("Gemini");
    expect(emptyText()).toContain("Claude");
    type("hi");
    enter();
    await settle();
    expect(sentAgent()).toBe("claude");
  });
  it("a recovered empty chat keeps the agent that was picked, and one that was automatic may still change", async () => {
    for (const auto of [false, true]) {
      fake.providers = loading();
      fake.lease = { epoch: 1, snapshot: { active: "u1", saved: false, pending: false, drafts: [["u1", { text: "", atts: [], incomplete: false, ctx: { agent: "codex", folder: null, choice: null, ...(auto ? { auto: true } : {}) } }]], unsent: [], selection: [0, 0] } };
      config = { hotkey_toggle: "Ctrl+Alt+A", dock_width: 420, language: "en", default_agent: "claude", default_cwd: "/w", last_agent: "claude", choices: {}, hotkey_new_chat: "Ctrl+N", hotkey_model: "Ctrl+Shift+M", glass_opacity: 100, show_quota: true, autostart: false };
      dock = mount(Dock, { target: document.body });
      await settle();
      for (const c of catalogs) handlers.catalog(c);
      await settle();
      if (!auto) expect(chip()).toContain("GPT");
      await deliver(["claude", "signed_in"], ["codex", "not_found"], ["agy", "not_found"]);
      if (auto) expect(chip()).not.toContain("GPT");
      else expect(chip()).toContain("GPT");
      unmount(dock!); dock = null; document.body.innerHTML = "";
      for (const k of Object.keys(handlers)) delete handlers[k];
    }
  });
  it("the picker open defers the automatic change; choosing a model there ends it", async () => {
    fake.providers = loading();
    await firstLaunch("agy");
    openPicker();
    await deliver(["agy", "not_found"], ["codex", "not_found"], ["claude", "signed_in"]);
    expect(document.querySelector(".picker .ag.on")!.textContent).toContain("Antigravity"); // not replaced under the user
    openPicker(); // closes it
    await settle();
    expect(emptyText()).toContain("Claude");
  });
  it("a model chosen while the start is pending binds the agent", async () => {
    fake.providers = loading();
    await firstLaunch("agy");
    openPicker();
    const mo = document.querySelector<HTMLElement>(".mo")!;
    mo.click();
    await settle();
    await deliver(["agy", "not_found"], ["codex", "not_found"], ["claude", "signed_in"]);
    expect(chip()).toContain("Gemini");
  });
});
