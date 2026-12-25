import type { Lease } from "#lib/recovery"
import { describe, it, expect, vi, beforeEach, afterEach, afterAll } from "vitest";
import { mount, unmount, flushSync, tick } from "svelte";
import catalogs from "./fixtures/catalogs.json";

// The dock with a saved history, against a fake Rust side.
const handlers: Record<string, (p: unknown) => void> = {};
const listeners: Record<string, ((p: unknown) => void)[]> = {};
let config: Record<string, unknown>;
function deferred<T>() {
  let resolve!: (v: T) => void, reject!: (e: unknown) => void;
  const promise = new Promise<T>((a, b) => { resolve = a; reject = b; });
  return { promise, resolve, reject };
}
const OLD = { id: "c-old", title: "old question", updated_at: Date.now() - 60_000, agent: "codex", running: false, unread: false };
const fake = {
  startCollapsed: false,
  glassGate: null as null | ReturnType<typeof deferred<string | null>>,
  collapse: vi.fn(async (on: boolean) => (on ? 52 : 420)),
  leaseGate: null as null | ReturnType<typeof deferred<void>>,
  lease: {epoch:1,snapshot:null} as Lease, saveRecovery: vi.fn(async (_epoch:number, _seq:number, _snapshot:import("#lib/recovery").Snapshot) => true),
  list: [] as unknown[],
  /** When set, each read of the list waits here (its rows are the ones of when it was asked). */
  listGate: null as null | (() => void)[],
  sends: [] as ReturnType<typeof deferred<number>>[],
  sendPrompt: vi.fn(),
  steerPrompt: vi.fn(),
  steerResult: null as null | Promise<void>,
  listConversations: vi.fn(),
  loadConversation: vi.fn(),
  openConversation: vi.fn(),
  switchAgent: vi.fn(),
  deleteConversation: vi.fn(),
  renameConversation: vi.fn(async (_id: string, _title: string) => {}),
  title: undefined as string | undefined,
  deleteAllConversations: vi.fn(),
  cancelPrompt: vi.fn(),
  agentCatalog: vi.fn(),
  switchFail: false,
  loads: 0,
  oldRunning: false,
  pending: [] as unknown[],
  pendingReply: null as Promise<unknown[]> | null,
  /** When set, each load waits here until the test answers it. */
  loadGate: null as null | ReturnType<typeof deferred<unknown>>[],
  convFolder: "/w",
  userImages: [] as string[],
  deleteFail: false,
  switchGate: null as null | ReturnType<typeof deferred<void>>,
  pastes: [] as ReturnType<typeof deferred<unknown>>[],
  imageGate: null as null | ReturnType<typeof deferred<string>>[],
  imageReads: 0,
  unsaved: false,
  quitApp: vi.fn(),
  quitBusy: false,
  /** The order of a rename and an update. */
  calls: [] as string[],
  install: null as null | ReturnType<typeof deferred<void>>,
  imageArgs: [] as [string, number | undefined][],
  imageFail: null as string | null,
  tools: [] as unknown[],
};
/** A saved chat as Rust returns it. */
function stored(id: string, running: boolean, answer: string) {
  return { id, title: fake.title, folder: fake.convFolder, running, turn: running ? 41 : null, unsaved: fake.unsaved, choice: { agent: "codex", model: null, effort: null }, messages: [
    { seq: 1, role: "user", text: "old question", agent: null, model: null, status: "done", images: fake.userImages, tools: [] },
    { seq: 2, role: "assistant", text: answer, agent: "codex", model: "gpt-6.2-sol", status: running ? "running" : "done", images: [], tools: fake.tools },
  ] };
}
vi.mock("#lib/api", async () => {
  // Several parts may listen to one event (the dock and its resize handle): each hears it.
  const listen = (name: string) => (f: (p: unknown) => void) => {
    (listeners[name] ??= []).push(f);
    handlers[name] = (p) => listeners[name].forEach((fn) => fn(p));
    return Promise.resolve(() => {});
  };
  return {
    recoveryReady: async () => {},
    setDockCollapsed: (on: boolean) => fake.collapse(on),
    dockCollapsed: () => Promise.resolve(fake.startCollapsed),
    beginRecovery: async () => { await fake.leaseGate?.promise; return fake.lease; }, saveRecovery: fake.saveRecovery,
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
    installUpdate: () => { fake.calls.push("install"); return fake.install?.promise ?? Promise.resolve(); },
    // Rust always reports every agent; the ones a test leaves out read as signed in.
    providerStatus: () => Promise.resolve((["agy", "codex", "claude"] as const).map((agent) => ([] as { agent: string }[]).find((p) => p.agent === agent) ?? { agent, auth_status: "signed_in", version: null, plan: null, login: "idle" })),
    refreshProvider: (agent: string) => Promise.resolve({ agent, auth_status: "unknown", version: null, plan: null, login: "idle" }),
    onProviderUpdated: listen("provider"),
    login: () => Promise.resolve(),
    cancelLogin: () => Promise.resolve(),
    logout: () => Promise.resolve(),
    setPermission: () => Promise.resolve(config),
    answerApproval: () => Promise.resolve(),
    pendingApprovals: () => fake.pendingReply ?? Promise.resolve(fake.pending),
    openCliTerminal: () => Promise.resolve(),
    hotkeyError: () => Promise.resolve(null),
    dockVisible: () => Promise.resolve(true),
    glassBackground: () => (fake.glassGate ? fake.glassGate.promise : Promise.resolve(null)),
    glassMode: () => Promise.resolve("image"),
    focusDock: () => Promise.resolve(),
    hideDock: () => Promise.resolve(),
    agentCatalog: (agent: string, cwd: string | null, cacheOnly?: boolean) => { fake.agentCatalog(agent, cwd, cacheOnly); return Promise.resolve({ agent, status: "loading", models: [], commands: [], skills: [], fetched_at: 0, cwd: "" }); },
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
    onFilesDropping: listen("dropping"),
    onDragState: listen("drag"),
    onConversationUpdated: listen("updated"),
    renameConversation: (id: string, title: string) => fake.renameConversation(id, title),
    onConversationDeleted: listen("deleted"),
    sendPrompt: (...a: unknown[]) => { fake.sendPrompt(...a); const d = deferred<number>(); fake.sends.push(d); return d.promise; },
    steerPrompt: (...a: unknown[]) => { fake.steerPrompt(...a); return fake.steerResult ?? Promise.resolve(); },
    cancelPrompt: (...a: unknown[]) => { fake.cancelPrompt(...a); return Promise.resolve(); },
    listConversations: (q: string, offset: number, limit: number) => { fake.listConversations(q, offset, limit); const rows = fake.list.slice(offset, offset + limit); const gate = fake.listGate; return gate ? new Promise((r) => gate.push(() => r(rows))) : Promise.resolve(rows); },
    loadConversation: (id: string) => {
      fake.loadConversation(id);
      fake.loads++;
      if (fake.loadGate) { const d = deferred<unknown>(); fake.loadGate.push(d); return d.promise; }
      return Promise.resolve(stored(id, fake.oldRunning, fake.oldRunning ? "snapshot v" + fake.loads : "old answer"));
    },
    openConversation: (...a: unknown[]) => { fake.openConversation(...a); return Promise.resolve(); },
    switchAgent: (...a: unknown[]) => { fake.switchAgent(...a); if (fake.switchGate) return fake.switchGate.promise; return fake.switchFail ? Promise.reject("busy") : Promise.resolve(); },
    setChoice: () => Promise.resolve(),
    deleteConversation: (...a: unknown[]) => { fake.deleteConversation(...a); return fake.deleteFail ? Promise.reject("busy") : Promise.resolve(); },
    deleteAllConversations: (...a: unknown[]) => { fake.deleteAllConversations(...a); return fake.deleteFail ? Promise.reject("delete_partial") : Promise.resolve(); },
    imageData: (p: string, max?: number) => {
      fake.imageReads++;
      fake.imageArgs.push([p, max]);
      if (fake.imageFail) return Promise.reject(fake.imageFail);
      if (fake.imageGate) { const d = deferred<string>(); fake.imageGate.push(d); return d.promise; }
      return p.includes("missing") ? Promise.reject("bad_attachment") : Promise.resolve("data:" + p);
    },
    pasteImage: () => { const d = deferred<unknown>(); fake.pastes.push(d); return d.promise; },
    searchFiles: () => new Promise(() => {}),
    openLocalFile: () => Promise.resolve(),
    onQuitBlocked: listen("quitBlocked"),
    quitApp: (...a: unknown[]) => { fake.quitApp(...a); return fake.quitBusy ? Promise.reject("busy") : Promise.resolve(); },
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
let dock: ReturnType<typeof mount> | null = null;
afterEach(() => { if (dock) unmount(dock); dock = null; document.body.innerHTML = ""; });
beforeEach(() => {
  fake.lease = {epoch:1,snapshot:null}; fake.leaseGate = null; fake.saveRecovery.mockClear(); fake.collapse.mockClear(); fake.startCollapsed = false; fake.glassGate = null;
  for (const k of Object.keys(handlers)) delete handlers[k];
  for (const k of Object.keys(listeners)) delete listeners[k];
  fake.list = [OLD];
  fake.listGate = null;
  fake.sends = [];
  fake.switchFail = false;
  fake.loads = 0;
  fake.oldRunning = false;
  fake.pending = [];
  fake.pendingReply = null;
  fake.loadGate = null;
  fake.convFolder = "/w";
  fake.userImages = [];
  fake.deleteFail = false;
  fake.tools = [];
  fake.switchGate = null;
  fake.pastes = [];
  fake.imageGate = null;
  fake.imageReads = 0;
  fake.unsaved = false;
  fake.imageArgs = [];
  fake.imageFail = null;
  fake.quitApp.mockClear();
  fake.agentCatalog.mockClear();
  for (const f of [fake.sendPrompt, fake.listConversations, fake.loadConversation, fake.openConversation, fake.switchAgent, fake.renameConversation, fake.deleteConversation, fake.deleteAllConversations, fake.cancelPrompt]) f.mockClear();
});
async function launch() {
  config = { hotkey_toggle: "Ctrl+Alt+A", dock_width: 420, language: "en", default_agent: "codex", default_cwd: "/w", last_agent: "codex", choices: {}, hotkey_new_chat: "Ctrl+N", hotkey_model: "Ctrl+Shift+M", glass_opacity: 100, show_quota: true, autostart: false };
  dock = mount(Dock, { target: document.body });
  await settle();
  for (const c of catalogs) handlers.catalog(c);
  await settle();
}
const box = () => document.querySelector("textarea") as HTMLTextAreaElement;
function type(v: string) { const ta = box(); ta.value = v; ta.setSelectionRange(v.length, v.length); ta.dispatchEvent(new Event("input", { bubbles: true })); flushSync(); }
function enter() { box().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })); flushSync(); }
const btn = (label: string) => document.querySelector(`button[aria-label="${label}"]`) as HTMLButtonElement;
async function openHistory() { btn("Chat history").click(); await settle(); }
const rows = () => [...document.querySelectorAll(".hist .row")] as HTMLElement[];

describe("history panel", () => {
  it("lists saved chats and opens one with its draft", async () => {
    await launch();
    await openHistory();
    expect(rows().map((r) => r.querySelector(".title")?.textContent)).toEqual(["old question"]);
    (rows()[0].querySelector(".open") as HTMLElement).click();
    await settle();
    expect(fake.loadConversation).toHaveBeenCalledWith("c-old");
    expect(fake.openConversation).toHaveBeenLastCalledWith("c-old");
    expect(document.body.textContent).toContain("old answer");
    type("draft for old");
    btn("New chat").click();
    await settle();
    expect(box().value).toBe("");
    await openHistory();
    (rows()[0].querySelector(".open") as HTMLElement).click();
    await settle();
    expect(box().value).toBe("draft for old");
  });

  it("a clicked notification shows its chat, whatever covered it", async () => {
    await launch();
    type("a draft");
    handlers.settings(undefined);
    await settle();
    expect(document.querySelector(".settings")).not.toBeNull();
    handlers.openChat("c-old");
    await settle();
    expect(document.querySelector(".settings")).toBeNull();
    expect(document.body.textContent).toContain("old answer");
    expect(fake.openConversation).toHaveBeenLastCalledWith("c-old");
    expect(document.activeElement).toBe(box());
    // Again for the chat already shown: only what covers it goes.
    await openHistory();
    fake.loadConversation.mockClear();
    handlers.openChat("c-old");
    await settle();
    expect(document.querySelector(".hist")).toBeNull();
    expect(fake.loadConversation).not.toHaveBeenCalled();
    expect(document.body.textContent).toContain("old answer");
  });

  it("moves focus before removing history and preserves the draft selection", async () => {
    await launch();
    await openRow();
    box().focus();
    type("draft");
    box().setSelectionRange(1, 4);
    for (const action of ["escape", "outside", "current"]) {
      const press = (el: Element) => el.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true }));
      expect(press(btn("Chat history"))).toBe(false);
      await openHistory();
      const search = document.querySelector(".hist input")!;
      expect(document.activeElement).toBe(search);
      expect(press(search)).toBe(true);
      let searchStillMounted = false;
      box().addEventListener("focus", () => { searchStillMounted = search.isConnected; }, { once: true });
      if (action === "escape") {
        search.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      } else {
        const target = document.querySelector<HTMLElement>(action === "outside" ? ".pickback" : ".hist .open")!;
        expect(press(target)).toBe(false);
        target.click();
      }
      await settle();
      expect(searchStillMounted).toBe(true);
      expect(search.isConnected).toBe(false);
      expect(document.activeElement).toBe(box());
      expect(box().value).toBe("draft");
      expect([box().selectionStart, box().selectionEnd]).toEqual([1, 4]);
    }
  });

  it("search asks Rust with the query", async () => {
    await launch();
    await openHistory();
    const s = document.querySelector(".hist input") as HTMLInputElement;
    s.value = "kiwi";
    s.dispatchEvent(new Event("input", { bubbles: true }));
    await new Promise((r) => setTimeout(r, 200));
    await settle();
    expect(fake.listConversations).toHaveBeenLastCalledWith("kiwi", 0, 50);
  });

  it("delete asks first, then removes", async () => {
    await launch();
    await openHistory();
    (rows()[0].querySelector(".del") as HTMLElement).click();
    await settle();
    expect(fake.deleteConversation).not.toHaveBeenCalled();
    (rows()[0].querySelector(".del.confirm") as HTMLElement).click();
    await settle();
    expect(fake.deleteConversation).toHaveBeenCalledWith("c-old");
    fake.list = []; // gone from Rust before the event
    handlers.deleted("c-old");
    await settle();
    expect(rows().length).toBe(0);
  });

  it("a reply in the background marks its chat unread; a running chat shows it", async () => {
    await launch();
    await openHistory();
    handlers.updated({ id: "other", title: "other chat", updated_at: Date.now(), agent: "claude", running: false, unread: true });
    handlers.updated({ ...OLD, running: true, updated_at: Date.now() - 1000 });
    await settle();
    expect(rows()[0].querySelector(".dot.unread")).not.toBeNull();
    expect(rows()[1].querySelector(".dot.run")).not.toBeNull();
  });
});

const chat = (id: string, o = {}) => ({ id, title: "chat " + id, updated_at: Date.now() - 60_000, agent: "codex", running: false, unread: false, ...o });
const chips = () => [...document.querySelectorAll<HTMLButtonElement>(".recent .chip")];
const barOf = (id: string) => chips().find((c) => c.textContent?.includes("chat " + id));
const find = async (q: string) => {
  const s = document.querySelector(".hist input") as HTMLInputElement;
  s.value = q;
  s.dispatchEvent(new Event("input", { bubbles: true }));
  await settle();
};

describe("the recent row and the search are apart", () => {
  const ten = () => Array.from({ length: 10 }, (_, i) => chat("n" + i, { updated_at: Date.now() - 60_000 * (i + 1) }));
  it("the recent row stays while searching and after opening a result, and History opens whole again", async () => {
    fake.list = ten();
    await launch();
    const names = chips().map((c) => c.textContent);
    expect(names.length).toBe(8);
    await openHistory();
    fake.list = [chat("n9")]; // what Rust finds
    await find("n9");
    await wait(200);
    await settle();
    expect(rows().length).toBe(1);
    expect(chips().map((c) => c.textContent)).toEqual(names);
    fake.list = ten();
    (rows()[0].querySelector(".open") as HTMLElement).click();
    await settle();
    expect(chips().length).toBe(8);
    await openHistory();
    expect((document.querySelector(".hist input") as HTMLInputElement).value).toBe("");
    expect(rows().length).toBe(10);
  });
  it("a search typed before the first list arrived does not leave the recent row empty", async () => {
    fake.list = ten();
    fake.listGate = [];
    await launch();
    await openHistory();
    fake.listGate.splice(0).forEach((go, i) => { if (i === 1) go(); }); // the read of the opened History
    await find("n9");
    await settle();
    expect(chips().length).toBe(8);
    fake.listGate = null;
  });
  it("a chat that starts shows at once among the results, however many others start", async () => {
    fake.list = [chat("a"), chat("b"), chat("d")];
    await launch();
    await openHistory();
    await find("chat");
    await wait(200);
    await settle();
    fake.listConversations.mockClear();
    const runs = (id: string) => rows().find((r) => r.textContent?.includes("chat " + id))?.querySelector(".dot.run");
    fake.list = fake.list.map((s) => ({ ...(s as object), running: true }));
    for (const id of ["a", "b"]) {
      handlers.updated(chat(id, { running: true }));
      await settle();
      expect(runs(id)).toBeTruthy();
      await wait(180);
    }
    // The matches are asked for again 300 ms after the first change: the second did not put it off.
    expect(fake.listConversations).toHaveBeenCalledTimes(1);
    expect(runs("d")).toBeTruthy();
  });
});

describe("the focus when a list changes under it", () => {
  const nine = () => Array.from({ length: 9 }, (_, i) => chat("n" + i, { updated_at: Date.now() - 60_000 * (i + 1) }));
  const focused = () => document.activeElement?.closest<HTMLElement>("[data-chat]")?.dataset.chat;
  /** The focus never falls to the body, not even for a moment. */
  const watch = () => { const lost: string[] = []; const f = (e: FocusEvent) => { if (!e.relatedTarget) lost.push((e.target as HTMLElement).className); }; document.addEventListener("focusout", f); return () => { document.removeEventListener("focusout", f); return lost; }; };
  it("a chip that moves keeps it, one that leaves the row hands it to the editor", async () => {
    fake.list = nine();
    await launch();
    chips()[7].focus();
    const lost = watch();
    handlers.updated(chat("n7", { updated_at: Date.now(), running: true }));
    await settle();
    expect(chips()[0].textContent).toContain("chat n7");
    expect(document.activeElement).toBe(chips()[0]);
    chips()[7].focus();
    handlers.updated(chat("n8", { updated_at: Date.now() + 1 })); // the ninth chat comes first
    await settle();
    expect(document.activeElement).toBe(box());
    expect(lost()).toEqual([]);
  });
  it("a change that moves nothing leaves it where it is", async () => {
    fake.list = nine();
    await launch();
    chips()[3].focus();
    let left = 0;
    chips()[3].addEventListener("blur", () => left++);
    handlers.updated(chat("n3", { updated_at: (fake.list[3] as { updated_at: number }).updated_at, running: true }));
    await settle();
    expect(chips()[3].querySelector(".agdot.run")).not.toBeNull();
    expect([left, document.activeElement === chips()[3]]).toEqual([0, true]);
    box().focus();
    handlers.updated(chat("n8", { updated_at: Date.now() }));
    await settle();
    expect(document.activeElement).toBe(box()); // someone else's focus
  });
  it("a row of History keeps it from one day to another, and gives it to the search when filtered out", async () => {
    const old = Date.now() - 3 * 86400_000;
    fake.list = [chat("a", { agent: "claude" }), chat("b", { agent: "claude", updated_at: old }), chat("d", { agent: "claude", updated_at: old - 1 })];
    await launch();
    await openHistory();
    const control = (id: string, sel: string) => document.querySelector<HTMLElement>(`.hist [data-chat="${id}"] ${sel}`)!;
    control("b", ".del").focus();
    const lost = watch();
    handlers.updated(chat("b", { agent: "claude", updated_at: Date.now() }));
    await settle();
    expect(focused()).toBe("b");
    expect(document.activeElement).toBe(control("b", ".del"));
    [...document.querySelectorAll<HTMLElement>(".hist .filters button")][1].click();
    await settle();
    control("d", ".open").focus();
    handlers.updated(chat("d", { agent: "codex", updated_at: old - 1 }));
    await settle();
    expect(document.activeElement).toBe(document.querySelector(".hist input"));
    expect(lost()).toEqual([]);
  });
});

describe("list entries that arrive late", () => {
  it("an older entry never replaces a newer one, in an event or in a list read before it", async () => {
    fake.list = [chat("a", { rev: 1 })];
    await launch();
    handlers.updated(chat("a", { running: true, rev: 5 }));
    handlers.updated(chat("a", { running: false, rev: 4 }));
    await settle();
    expect(barOf("a")?.querySelector(".agdot.run")).toBeTruthy();
    handlers.updated(chat("a", { running: false, rev: 7 }));
    handlers.updated(chat("a", { running: true, rev: 6 }));
    await settle();
    expect(barOf("a")?.querySelector(".agdot.run")).toBeFalsy();
    fake.list = [chat("a", { running: true, rev: 3 })]; // read before, answered after
    await openHistory();
    expect(rows()[0].querySelector(".dot.run")).toBeNull();
    expect(barOf("a")?.querySelector(".agdot.run")).toBeFalsy();
  });
  it("an entry read before its chat was deleted does not bring the chat back; the id used again does", async () => {
    fake.list = [chat("a", { rev: 1 })];
    await launch();
    fake.list = [];
    listeners.deleted.forEach((f) => (f as (id: string, rev: number) => void)("a", 5));
    handlers.updated(chat("a", { running: true, rev: 4 }));
    await settle();
    expect(chips().length).toBe(0); // before the list is read again
    fake.list = [chat("a", { running: true, rev: 6 })]; // Rust has it before it tells of it
    handlers.updated(chat("a", { running: true, rev: 6 }));
    await wait(80); // the list read again after the delete
    await settle();
    expect(chips().length).toBe(1);
  });
  it("an old end does not stop the following of a chat whose newer answer runs", async () => {
    fake.oldRunning = true;
    fake.list = [{ ...OLD, running: true, rev: 1 }];
    await launch();
    await openRow();
    handlers.updated({ ...OLD, running: true, rev: 5 });
    const n = fake.loads;
    handlers.updated({ ...OLD, running: false, rev: 4 });
    await settle();
    expect(fake.loads).toBe(n); // no final read
  });
});

describe("a followed chat that goes on by itself", () => {
  for (const when of ["the final read", "a poll"]) {
    it(`a turn that starts during ${when} is followed to its own end`, async () => {
      fake.oldRunning = true;
      fake.list = [{ ...OLD, running: true }];
      await launch();
      await openRow();
      const gate: ReturnType<typeof deferred<unknown>>[] = (fake.loadGate = []);
      if (when === "a poll") await wait(750);
      else handlers.updated({ ...OLD, running: false });
      await settle();
      expect(gate.length).toBe(1);
      fake.loadGate = null;
      // The agent goes on by itself while the answer before is still being read.
      handlers.updated({ ...OLD, running: true });
      handlers.agent({ type: "auto_turn", conv_id: "c-old", agent: "codex" });
      gate[0].resolve(stored("c-old", false, "the answer before"));
      await settle();
      await wait(750);
      await settle();
      expect(btn("Stop")).not.toBeNull();
      expect(document.querySelector(".chat")!.textContent).toContain("snapshot v");
      fake.oldRunning = false;
      handlers.updated({ ...OLD, running: false });
      await settle();
      expect(btn("Stop")).toBeNull();
      expect(document.querySelector(".chat")!.textContent).toContain("old answer");
    });
  }
});

describe("concurrent chats", () => {
  it("a new chat leaves the running one alone", async () => {
    await launch();
    type("hi");
    enter();
    await settle();
    expect(fake.sendPrompt).toHaveBeenCalledTimes(1);
    expect(btn("New chat").disabled).toBe(false);
    btn("New chat").click();
    await settle();
    expect(fake.cancelPrompt).not.toHaveBeenCalled();
    expect(fake.openConversation).toHaveBeenLastCalledWith(null);
  });

  it("the limit refusal gives the draft back with its message", async () => {
    await launch();
    type("hi");
    enter();
    fake.sends[0].reject("limit");
    await settle();
    expect(box().value).toBe("hi");
    expect(document.body.textContent).toContain("Four replies are running");
  });
});

describe("agent switch in a chat", () => {
  it("keeps the editor caret when pressing context and model controls after a reply", async () => {
    await launch();
    await openRow();
    box().focus();
    type("draft");
    box().setSelectionRange(1, 3);
    const press = (selector: string, button = 0) => {
      const down = new MouseEvent("mousedown", { button, bubbles: true, cancelable: true });
      document.querySelector(selector)!.dispatchEvent(down);
      return down.defaultPrevented;
    };
    expect(press("textarea")).toBe(false);
    expect(press(".rings .ring", 2)).toBe(false);
    expect(press(".rings .ring .rl")).toBe(true);
    expect(press(".crow .chipbtn .nm")).toBe(true);
    (document.querySelector(".crow .chipbtn") as HTMLButtonElement).click();
    await settle();
    expect(press(".picker .ag img")).toBe(true);
    expect(press(".picker .mo .n")).toBe(true);
    expect([box().selectionStart, box().selectionEnd]).toEqual([1, 3]);
  });

  it("stays in the conversation and the next message goes to the new agent", async () => {
    await launch();
    type("hi");
    enter();
    fake.sends[0].resolve(1);
    await settle();
    const conv = fake.sendPrompt.mock.calls[0][0];
    handlers.agent({ type: "turn_end", conv_id: conv, stop_reason: "end_turn" });
    await new Promise((r) => setTimeout(r, 50)); // events are applied once per animation frame
    await settle();
    (document.querySelector(".crow .chipbtn") as HTMLButtonElement).click();
    flushSync();
    const claude = [...document.querySelectorAll(".agents .ag")].find((b) => b.textContent?.includes("Claude")) as HTMLButtonElement;
    // WebKitGTK computes a document caret offset against the updated chat and picker.
    const selection = window.getSelection()!;
    selection.collapse(claude, claude.childNodes.length);
    expect(selection.rangeCount).toBe(1);
    claude.click();
    await settle();
    expect(selection.rangeCount).toBe(0);
    expect(fake.switchAgent).toHaveBeenCalledWith(conv, expect.objectContaining({ agent: "claude" }));
    // Nothing is drawn until a message goes to the new agent; then "Codex → Claude".
    expect(document.querySelector(".switchline")).toBeNull();
    type("next");
    enter();
    await settle();
    expect(document.querySelector(".switchline")?.textContent?.replace(/\s+/g, " ").trim()).toBe("Codex → Claude");
    expect(fake.sendPrompt.mock.calls[1][0]).toBe(conv);
    expect(fake.sendPrompt.mock.calls[1][1]).toBe("claude");
  });
});

const openRow = async (i = 0) => { await openHistory(); (rows()[i].querySelector(".open") as HTMLElement).click(); await settle(); };
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

describe("review fixes", () => {
  it("a late list of waiting requests never brings back one already answered", async () => {
    fake.oldRunning = true;
    fake.list = [{ ...OLD, running: true }];
    let reply!: (l: unknown[]) => void;
    fake.pendingReply = new Promise((r) => (reply = r));
    await launch();
    await openRow();
    handlers.agent({ type: "approval", conv_id: "c-old", id: "p1", kind: "command", title: "ls", always: false, once: true });
    handlers.agent({ type: "approval_done", conv_id: "c-old", id: "p1" });
    await settle();
    reply([{ id: "p1", kind: "command", title: "ls", always: false, once: true }]); // read before the answer
    await wait(20);
    await settle();
    expect(document.querySelector(".ap-card")).toBeNull();
    fake.oldRunning = false;
  });
  it("a reopened running chat shows the permission request still waiting, and its live answers", async () => {
    fake.oldRunning = true;
    fake.list = [{ ...OLD, running: true }];
    fake.pending = [{ id: "p1", kind: "command", title: "rm -rf build", always: false, once: true }];
    await launch();
    await openRow();
    await wait(50);
    await settle();
    expect(document.querySelector(".ap-card")).not.toBeNull();
    // The chat is followed (its stream is ignored), but its requests still come and go.
    handlers.agent({ type: "approval", conv_id: "c-old", id: "p2", kind: "command", title: "ls", always: false, once: true });
    await settle();
    expect(document.querySelectorAll(".ap-card").length).toBe(2);
    handlers.agent({ type: "approval_done", conv_id: "c-old", id: "p1" });
    await settle();
    expect(document.querySelectorAll(".ap-card").length).toBe(1);
    // The next history poll keeps the waiting card.
    await wait(900);
    await settle();
    expect(document.querySelectorAll(".ap-card").length).toBe(1);
    fake.oldRunning = false;
  });
  it("a reopened running chat follows its history instead of the live stream", async () => {
    fake.oldRunning = true;
    fake.list = [{ ...OLD, running: true }];
    await launch();
    await openRow();
    expect(document.body.textContent).toContain("snapshot v1");
    handlers.agent({ type: "text_delta", conv_id: "c-old", text: "LIVE-DUP" });
    await wait(900);
    await settle();
    expect(document.body.textContent).not.toContain("LIVE-DUP");
    expect(fake.loads).toBeGreaterThanOrEqual(2);
    fake.oldRunning = false;
    handlers.updated({ ...OLD, running: false, updated_at: Date.now() });
    await settle();
    await wait(50);
    await settle();
    expect(document.body.textContent).toContain("old answer");
    const after = fake.loads;
    await wait(900);
    expect(fake.loads).toBe(after);
  });
  it("a message sent into a followed chat stays shown while snapshots without it arrive", async () => {
    fake.oldRunning = true;
    fake.list = [{ ...OLD, running: true }];
    await launch();
    await openRow();
    let taken = () => {};
    fake.steerResult = new Promise<void>((yes) => (taken = yes));
    type("sent meanwhile");
    box().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", ctrlKey: true, bubbles: true, cancelable: true }));
    await settle();
    fake.steerResult = null;
    const shown = () => [...document.querySelectorAll(".msg.me")].filter((m) => m.textContent?.includes("sent meanwhile")).length;
    const loads = fake.loads;
    await wait(900);
    await settle();
    expect(fake.loads).toBeGreaterThan(loads);
    expect(shown()).toBe(1);
    // The turn's last snapshot is read before the agent's answer to the send arrives.
    fake.oldRunning = false;
    handlers.updated({ ...OLD, running: false, updated_at: Date.now() });
    await wait(50);
    await settle();
    taken();
    await settle();
    expect(shown()).toBe(1);
  });  it.each([["after the final snapshot", false], ["while the final snapshot is being read", true]])("a command of a followed chat that fails %s shows its result", async (_n, early) => {
    fake.tools = [{ kind: "command", title: "make", output: "", cut: false, exit_code: null, ok: null }];
    fake.oldRunning = true;
    fake.list = [{ ...OLD, running: true }];
    await launch();
    await openRow();
    fake.oldRunning = false;
    const gate: ReturnType<typeof deferred<unknown>>[] = [];
    fake.loadGate = gate;
    handlers.agent({ type: "turn_end", conv_id: "c-old", stop_reason: "end_turn" });
    await settle();
    const done = () => handlers.agent({ type: "tool_done", conv_id: "c-old", call_id: "x", output: "broke", exit_code: 11, ok: false, call: [0, 0] });
    if (early) done();
    for (const g of gate) g.resolve(stored("c-old", false, "old answer"));
    await settle();
    if (!early) done();
    await wait(50);
    await settle();
    fake.loadGate = null;
    (document.querySelector(".msg.ai .act") as HTMLButtonElement).click();
    await settle();
    expect(document.querySelectorAll(".msg.ai .call")).toHaveLength(1);
    expect(document.querySelector(".msg.ai .call.bad")?.textContent).toContain("11");
  });

  it("a message refused after its turn failed out of sight waits for the user when the chat is reopened", async () => {
    fake.oldRunning = true;
    fake.list = [{ ...OLD, running: true }];
    await launch();
    await openRow();
    let refuse = (_: string) => {};
    fake.steerResult = new Promise((_, no) => (refuse = no));
    type("left behind");
    box().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", ctrlKey: true, bubbles: true, cancelable: true }));
    await settle();
    fake.steerResult = null;
    ([...document.querySelectorAll("button")].find((b) => /New chat/.test((b.getAttribute("aria-label") ?? "") + b.title + b.textContent)) as HTMLButtonElement).click();
    await settle();
    fake.oldRunning = false;
    handlers.agent({ type: "error", conv_id: "c-old", code: "crashed" });
    handlers.updated({ ...OLD, running: false, updated_at: Date.now() });
    await settle();
    await openRow();
    await settle();
    refuse("no_turn");
    await settle();
    expect(fake.sendPrompt).not.toHaveBeenCalled();
    expect(document.querySelector(".queue.paused")?.textContent).toContain("left behind");
  });

  it("a refused agent switch changes nothing", async () => {
    await launch();
    type("hi");
    enter();
    fake.sends[0].resolve(1);
    await settle();
    handlers.agent({ type: "turn_end", conv_id: fake.sendPrompt.mock.calls[0][0], stop_reason: "end_turn" });
    await wait(50);
    await settle();
    fake.switchFail = true;
    (document.querySelector(".crow .chipbtn") as HTMLButtonElement).click();
    flushSync();
    ([...document.querySelectorAll(".agents .ag")].find((b) => b.textContent?.includes("Claude")) as HTMLButtonElement).click();
    await settle();
    expect(document.body.textContent).not.toContain("Switched to");
    type("next");
    enter();
    await settle();
    expect(fake.sendPrompt.mock.calls[1][1]).toBe("codex");
  });

  it("an unsaved draft comes back with New chat", async () => {
    await launch();
    type("unsent words");
    await openRow();
    btn("New chat").click();
    await settle();
    expect(box().value).toBe("unsent words");
  });

  it("a send refused after leaving keeps its draft", async () => {
    await launch();
    type("hi");
    enter();
    await settle();
    await openRow();
    fake.sends[0].reject("limit");
    await settle();
    btn("New chat").click();
    await settle();
    expect(box().value).toBe("hi");
  });

  it("a search is not disturbed by other chats finishing", async () => {
    await launch();
    await openHistory();
    const s = document.querySelector(".hist input") as HTMLInputElement;
    s.value = "kiwi";
    s.dispatchEvent(new Event("input", { bubbles: true }));
    await wait(200);
    await settle();
    handlers.updated({ id: "other", title: "other chat", updated_at: Date.now(), agent: "claude", running: false, unread: true });
    await wait(400);
    await settle();
    expect(rows().map((r) => r.querySelector(".title")?.textContent)).toEqual(["old question"]);
  });

  it("answers show the model that gave them, and opening reads the catalog cache only", async () => {
    await launch();
    fake.agentCatalog.mockClear();
    await openRow();
    expect(document.body.textContent).toContain("Codex · GPT-6.2-Sol");
    expect(fake.agentCatalog.mock.calls.every((c) => c[2] === true)).toBe(true);
    expect(fake.agentCatalog).toHaveBeenCalled();
  });
});

const TWO = { id: "c-two", title: "second chat", updated_at: Date.now() - 120_000, agent: "codex", running: false, unread: false };
async function search(q: string) {
  const s = document.querySelector(".hist input") as HTMLInputElement;
  s.value = q;
  s.dispatchEvent(new Event("input", { bubbles: true }));
  await wait(200);
  await settle();
}
async function finishFirstTurn() {
  type("hi");
  enter();
  fake.sends[0].resolve(1);
  await settle();
  handlers.agent({ type: "turn_end", conv_id: fake.sendPrompt.mock.calls[0][0], stop_reason: "end_turn" });
  await wait(50);
  await settle();
}
function pickClaude() {
  (document.querySelector(".crow .chipbtn") as HTMLButtonElement).click();
  flushSync();
  ([...document.querySelectorAll(".agents .ag")].find((b) => b.textContent?.includes("Claude")) as HTMLButtonElement).click();
}

describe("second review fixes", () => {
  it("a send tells Rust which chat is on screen before it goes", async () => {
    await launch();
    type("hi");
    enter();
    await settle();
    const conv = fake.sendPrompt.mock.calls[0][0];
    const opens = fake.openConversation.mock.calls.map((c, i) => [c[0], fake.openConversation.mock.invocationCallOrder[i]]);
    const sentAt = fake.sendPrompt.mock.invocationCallOrder[0];
    expect(opens.filter(([id, at]) => id === conv && (at as number) < sentAt).length).toBe(1);
  });

  it("a delta queued before the end is not added again after the final reload", async () => {
    fake.oldRunning = true;
    fake.list = [{ ...OLD, running: true }];
    await launch();
    await openRow();
    handlers.agent({ type: "text_delta", conv_id: "c-old", text: "QUEUED-DUP" });
    fake.oldRunning = false;
    handlers.updated({ ...OLD, running: false, updated_at: Date.now() });
    await wait(60);
    await settle();
    expect(document.body.textContent).toContain("old answer");
    expect(document.body.textContent).not.toContain("QUEUED-DUP");
  });

  it("a poll answered after the end does not bring Stop back", async () => {
    fake.oldRunning = true;
    fake.list = [{ ...OLD, running: true }];
    await launch();
    await openRow();
    fake.loadGate = [];
    await wait(760); // one poll is now waiting
    expect(fake.loadGate.length).toBe(1);
    handlers.updated({ ...OLD, running: false, updated_at: Date.now() });
    await settle();
    const final = fake.loadGate[fake.loadGate.length - 1];
    final.resolve(stored("c-old", false, "old answer"));
    await settle();
    fake.loadGate[0].resolve(stored("c-old", true, "stale snapshot"));
    await settle();
    expect(document.body.textContent).toContain("old answer");
    expect(document.body.textContent).not.toContain("stale snapshot");
    expect(btn("Stop")).toBeNull();
  });

  it("leaving the dock stops following", async () => {
    fake.oldRunning = true;
    fake.list = [{ ...OLD, running: true }];
    await launch();
    await openRow();
    unmount(dock!);
    dock = null;
    const n = fake.loads;
    await wait(800);
    expect(fake.loads).toBe(n);
  });

  it("a first send refused on screen comes back with New chat after visiting history", async () => {
    await launch();
    type("first words");
    enter();
    fake.sends[0].reject("limit");
    await settle();
    expect(box().value).toBe("first words");
    await openRow();
    btn("New chat").click();
    await settle();
    expect(box().value).toBe("first words");
  });

  it("a saved chat filtered out of the list is never reopened as a new one", async () => {
    fake.list = [OLD, TWO];
    await launch();
    await openRow(0);
    type("to old");
    enter();
    await settle();
    await openHistory();
    fake.list = [TWO];
    await search("second");
    (rows()[0].querySelector(".open") as HTMLElement).click();
    await settle();
    fake.sends[0].reject("limit");
    await settle();
    btn("New chat").click();
    await settle();
    type("fresh");
    enter();
    await settle();
    expect(fake.sendPrompt.mock.calls[1][0]).not.toBe("c-old");
  });

  it("text typed while a chat opens stays with the chat it was typed in", async () => {
    await launch();
    fake.loadGate = [];
    await openHistory();
    (rows()[0].querySelector(".open") as HTMLElement).click();
    await settle();
    type("late words");
    fake.loadGate[0].resolve(stored("c-old", false, "old answer"));
    await settle();
    btn("New chat").click();
    await settle();
    expect(box().value).toBe("late words");
  });

  it("New chat from an empty chat cancels an open still loading", async () => {
    await launch();
    fake.loadGate = [];
    await openHistory();
    (rows()[0].querySelector(".open") as HTMLElement).click();
    await settle();
    btn("New chat").click();
    await settle();
    fake.loadGate[0].resolve(stored("c-old", false, "old answer"));
    await settle();
    expect(document.body.textContent).not.toContain("old answer");
  });

  it("a skill send waits for the catalog of the chat's own folder", async () => {
    fake.convFolder = "/p";
    await launch();
    await openRow();
    fake.agentCatalog.mockClear();
    type("$review please");
    enter();
    await settle();
    expect(fake.sendPrompt).not.toHaveBeenCalled();
    expect(fake.agentCatalog).toHaveBeenCalledWith("codex", "/p", false);
    expect(box().value).toBe("$review please");
  });

  it("deleting a row does not skip the next page", async () => {
    fake.list = Array.from({ length: 60 }, (_, i) => ({ ...OLD, id: "r" + i, title: "row " + i, updated_at: Date.now() - i * 1000 }));
    await launch();
    await openHistory();
    expect(rows().length).toBe(50);
    fake.list = fake.list.slice(1);
    handlers.deleted("r0");
    await wait(100); // the list is read again once the deletes stop
    await settle();
    (document.querySelector(".hist .rows") as HTMLElement).dispatchEvent(new Event("scroll"));
    await settle();
    expect(rows().map((r) => r.querySelector(".title")?.textContent)).toContain("row 50");
    expect(rows().length).toBe(59);
  });

  it("61 images all show and only the missing one says so", async () => {
    fake.userImages = [...Array.from({ length: 61 }, (_, i) => "/d/attachments/i" + i + ".png"), "/d/attachments/missing.png"];
    await launch();
    await openRow();
    await wait(50);
    await settle();
    expect(document.querySelectorAll(".msg.me .imgs img").length).toBe(61);
    expect(document.querySelectorAll(".msg.me .imgmissing").length).toBe(1);
  });

  it("a failed delete says so", async () => {
    fake.deleteFail = true;
    await launch();
    await openHistory();
    (rows()[0].querySelector(".del") as HTMLElement).click();
    await settle();
    (rows()[0].querySelector(".del.confirm") as HTMLElement).click();
    await settle();
    expect(document.body.textContent).toContain("could not be deleted");
    expect(rows().length).toBe(1);
  });

  it("nothing is sent while an agent switch is pending", async () => {
    await launch();
    await finishFirstTurn();
    fake.switchGate = deferred<void>();
    pickClaude();
    await settle();
    type("during switch");
    enter();
    await settle();
    expect(fake.sendPrompt).toHaveBeenCalledTimes(1);
    expect(box().value).toBe("during switch");
    fake.switchGate.resolve();
    await settle();
    enter();
    await settle();
    expect(fake.sendPrompt.mock.calls[1][1]).toBe("claude");
  });
});

describe("third review fixes", () => {
  it("Stop pressed before the send is acknowledged stops that send right away", async () => {
    await launch();
    type("hi");
    enter();
    await settle();
    const [conv, , , , opts] = fake.sendPrompt.mock.calls[0];
    btn("Stop").click();
    await settle();
    expect(fake.cancelPrompt).toHaveBeenCalledWith(conv, null, opts.req);
  });

  it("a send says whether it starts a chat or continues one", async () => {
    await launch();
    type("hi");
    enter();
    fake.sends[0].resolve(1);
    await settle();
    expect(fake.sendPrompt.mock.calls[0][4]).toEqual(expect.objectContaining({ fresh: true }));
    await openRow();
    type("more");
    enter();
    await settle();
    expect(fake.sendPrompt.mock.calls[1][4]).toEqual(expect.objectContaining({ fresh: false }));
  });

  it("an open still loading is dropped when its chat is deleted", async () => {
    await launch();
    fake.loadGate = [];
    await openHistory();
    (rows()[0].querySelector(".open") as HTMLElement).click();
    await settle();
    fake.list = [];
    handlers.deleted("c-old");
    await settle();
    fake.loadGate[0].resolve(stored("c-old", false, "old answer"));
    await settle();
    expect(document.body.textContent).not.toContain("old answer");
  });
});

describe("third review: dock", () => {
  it("a second agent pick while one is being recorded is ignored", async () => {
    await launch();
    await finishFirstTurn();
    fake.switchGate = deferred<void>();
    pickClaude();
    await settle();
    (document.querySelector(".crow .chipbtn") as HTMLButtonElement)?.click();
    flushSync();
    ([...document.querySelectorAll(".agents .ag")].find((b) => b.textContent?.includes("agy") || b.textContent?.includes("Antigravity")) as HTMLButtonElement | undefined)?.click();
    await settle();
    expect(fake.switchAgent).toHaveBeenCalledTimes(1);
    fake.switchGate.resolve();
    await settle();
  });

  it("a refused first send comes back under the agent it was written for", async () => {
    await launch();
    (document.querySelector(".crow .chipbtn") as HTMLButtonElement).click();
    flushSync();
    ([...document.querySelectorAll(".agents .ag")].find((b) => b.textContent?.includes("Claude")) as HTMLButtonElement).click();
    await settle();
    type("for claude");
    enter();
    await settle();
    expect(fake.sendPrompt.mock.calls[0][1]).toBe("claude");
    await openRow(); // a Codex chat
    fake.sends[0].reject("limit");
    await settle();
    btn("New chat").click();
    await settle();
    expect(box().value).toBe("for claude");
    enter();
    await settle();
    expect(fake.sendPrompt.mock.calls[1][1]).toBe("claude");
  });

  it("deleting the chat on screen brings back the unsent draft", async () => {
    await launch();
    type("keep me");
    await openRow();
    fake.list = [];
    handlers.deleted("c-old");
    await settle();
    expect(box().value).toBe("keep me");
  });

  it("an image still being read is never sent as a placeholder after leaving and coming back", async () => {
    await launch();
    type("look ");
    box().dispatchEvent(new Event("paste", { bubbles: true, cancelable: true }));
    await settle();
    expect(fake.pastes.length).toBe(1);
    await openRow();
    btn("New chat").click();
    await settle();
    enter();
    await settle();
    expect(fake.sendPrompt).not.toHaveBeenCalled();
  });

  it("a background delta never lands in a chat opened before its frame", async () => {
    await launch();
    handlers.agent({ type: "text_delta", conv_id: "c-old", text: "BG-DUP" });
    await openRow();
    await wait(50);
    await settle();
    expect(document.body.textContent).not.toContain("BG-DUP");
  });

  it("a final read that is still running keeps following", async () => {
    fake.oldRunning = true;
    fake.list = [{ ...OLD, running: true }];
    await launch();
    await openRow();
    handlers.updated({ ...OLD, running: false, updated_at: Date.now() });
    await settle(); // the final read says it is still running
    const n = fake.loads;
    await wait(800);
    expect(fake.loads).toBeGreaterThan(n);
    fake.oldRunning = false;
    await wait(800);
    await settle();
    expect(btn("Stop")).toBeNull();
  });

  it("a skill send waits when the folder's catalog could not be read", async () => {
    fake.convFolder = "/p";
    await launch();
    handlers.catalog({ agent: "codex", status: "failed", models: [], commands: [], skills: [], fetched_at: 1, cwd: "/p" });
    await openRow();
    type("$review please");
    enter();
    await settle();
    expect(fake.sendPrompt).not.toHaveBeenCalled();
  });

  it("deleting many chats asks for the list once", async () => {
    fake.list = Array.from({ length: 5 }, (_, i) => ({ ...OLD, id: "r" + i, title: "row " + i }));
    await launch();
    await openHistory();
    fake.listConversations.mockClear();
    fake.list = [];
    for (let i = 0; i < 5; i++) handlers.deleted("r" + i);
    await wait(150);
    await settle();
    expect(fake.listConversations).toHaveBeenCalledTimes(1);
  });

  it("images are read a few at a time", async () => {
    fake.userImages = Array.from({ length: 20 }, (_, i) => "/d/attachments/i" + i + ".png");
    fake.imageGate = [];
    await launch();
    await openRow();
    await settle();
    expect(fake.imageGate.length).toBeLessThanOrEqual(4);
    for (const d of fake.imageGate) d.resolve("data:x");
    await settle();
  });
});

describe("fourth review", () => {
  it("an answer the history could not save says so, also after reopening", async () => {
    await launch();
    type("hi");
    enter();
    const conv = fake.sendPrompt.mock.calls[0][0];
    fake.sends[0].resolve(1);
    await settle();
    handlers.agent({ type: "notice", conv_id: conv, code: "history_unsaved" });
    await settle();
    expect(document.querySelector(".unsaved")).not.toBeNull();
    expect(document.body.textContent).not.toContain("history_unsaved");
    handlers.agent({ type: "notice", conv_id: conv, code: "history_saved" });
    await settle();
    expect(document.querySelector(".unsaved")).toBeNull();
    fake.unsaved = true;
    await openRow();
    expect(document.querySelector(".unsaved")).not.toBeNull();
  });

  it("quit asks before dropping answers it could not save", async () => {
    await launch();
    handlers.quitBlocked(2);
    await settle();
    expect(document.querySelector(".quitask")?.textContent).toContain("2");
    btn("Try again").click();
    await settle();
    // `again`: an answer of this question (an update held by it installs only then).
    expect(fake.quitApp).toHaveBeenLastCalledWith(false, true);
    handlers.quitBlocked(1);
    await settle();
    btn("Quit anyway").click();
    await settle();
    expect(fake.quitApp).toHaveBeenLastCalledWith(true, true);
  });

  it("an update held by the question waits for an answer started meanwhile", async () => {
    await launch();
    handlers.quitBlocked(1);
    await settle();
    fake.quitBusy = true;
    btn("Try again").click();
    await settle();
    fake.quitBusy = false;
    expect(document.querySelector(".quitask")?.textContent).toContain("1");
    expect(document.querySelector(".toast")?.textContent).toContain("Finish or stop the running answer first");
  });

  it("Stop in a followed chat names the turn it saw running", async () => {
    fake.oldRunning = true;
    await launch();
    await openRow();
    btn("Stop").click();
    await settle();
    expect(fake.cancelPrompt).toHaveBeenLastCalledWith("c-old", 41);
  });

  it("a first send refused after leaving keeps it and what was typed after it", async () => {
    await launch();
    type("FIRST-A");
    enter();
    await settle();
    type("LATER-B");
    await openRow();
    fake.sends[0].reject("limit");
    await settle();
    btn("New chat").click();
    await settle();
    expect(box().value).toContain("FIRST-A");
    expect(box().value).toContain("LATER-B");
  });

  it("any refusal before the agent got the message gives the draft back", async () => {
    await launch();
    type("SKILL-Q");
    enter();
    await settle();
    fake.sends[0].reject("skill_unknown");
    await settle();
    expect(box().value).toBe("SKILL-Q");
    expect(document.querySelector(".err")).toBeNull();
    expect(document.body.textContent).not.toContain("SKILL-Q" + "SKILL-Q");
  });

  it("New chat from an empty new chat reaches a refused draft", async () => {
    await launch();
    type("REFUSED-X");
    enter();
    await settle();
    btn("New chat").click();
    await settle();
    fake.sends[0].reject("busy");
    await settle();
    btn("New chat").click();
    await settle();
    expect(box().value).toBe("REFUSED-X");
  });

  it("two images read across a visit away never leave Send waiting", async () => {
    await launch();
    type("look ");
    box().dispatchEvent(new Event("paste", { bubbles: true, cancelable: true }));
    await settle();
    box().dispatchEvent(new Event("paste", { bubbles: true, cancelable: true }));
    await settle();
    expect(fake.pastes.length).toBe(2);
    await openRow();
    fake.pastes[0].resolve({ path: "/d/attachments/a.png", url: "data:a", error: null });
    await settle();
    btn("New chat").click();
    await settle();
    fake.pastes[1].resolve({ path: "/d/attachments/b.png", url: "data:b", error: null });
    await settle();
    enter();
    await settle();
    expect(fake.sendPrompt).toHaveBeenCalledTimes(1);
  });

  it("keeps the draft and caret through mouse preview in a saved chat", async () => {
    await launch();
    await openRow();
    box().focus();
    type("draft ");
    box().dispatchEvent(new Event("paste", { bubbles: true, cancelable: true }));
    fake.pastes[0].resolve({ path: "/d/attachments/test.png", url: "data:test", error: null });
    await settle();
    const text = box().value;
    box().setSelectionRange(1, 4);
    const down = (sel: string) => document.querySelector(sel)!.dispatchEvent(
      new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0 }));
    expect(down(".att .peek img")).toBe(false);
    document.querySelector<HTMLElement>(".att .peek")!.click();
    await settle();
    expect(down(".lb img")).toBe(false);
    expect(down(".lb .x")).toBe(false);
    enter();
    expect(fake.sendPrompt).not.toHaveBeenCalled();
    document.querySelector<HTMLElement>(".lb .x")!.click();
    await settle();
    expect(document.querySelector(".lb")).toBeNull();
    expect(document.activeElement).toBe(box());
    expect(box().value).toBe(text);
    expect([box().selectionStart, box().selectionEnd]).toEqual([1, 4]);
    expect(down(".att .rm")).toBe(false);
  });

  it("a transcript shows small copies; the lightbox reads the original", async () => {
    fake.userImages = ["/d/attachments/one.png"];
    await launch();
    await openRow();
    expect(fake.imageArgs).toEqual([["/d/attachments/one.png", 480]]);
    (document.querySelector(".imgbtn") as HTMLButtonElement).click();
    await settle();
    expect(fake.imageArgs.at(-1)).toEqual(["/d/attachments/one.png", undefined]);
  });

  it("an image that could not be read for now is read again next time", async () => {
    fake.userImages = ["/d/attachments/one.png"];
    fake.imageFail = "read_failed";
    await launch();
    await openRow();
    btn("New chat").click();
    await settle();
    fake.imageFail = null;
    await openRow();
    expect(fake.imageReads).toBe(2);
  });

  it("reads still waiting for a chat that was left are dropped", async () => {
    fake.userImages = Array.from({ length: 20 }, (_, i) => "/d/attachments/i" + i + ".png");
    fake.imageGate = [];
    await launch();
    await openRow();
    expect(fake.imageReads).toBe(4);
    btn("New chat").click();
    await settle();
    for (const d of fake.imageGate) d.resolve("data:x");
    await settle();
    expect(fake.imageReads).toBe(4);
  });

  it("the quit prompt can be put off to stay open", async () => {
    await launch();
    handlers.quitBlocked(1);
    await settle();
    btn("Stay open").click();
    await settle();
    expect(document.querySelector(".quitask")).toBeNull();
    handlers.quitBlocked(1);
    await settle();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    await settle();
    expect(document.querySelector(".quitask")).toBeNull();
    expect(fake.quitApp).not.toHaveBeenCalled();
  });

  it("the quit prompt goes away once everything is saved", async () => {
    await launch();
    type("hi");
    enter();
    const conv = fake.sendPrompt.mock.calls[0][0];
    fake.sends[0].resolve(1);
    await settle();
    handlers.agent({ type: "notice", conv_id: conv, code: "history_unsaved" });
    handlers.quitBlocked(1);
    await settle();
    handlers.agent({ type: "notice", conv_id: conv, code: "history_saved" });
    await settle();
    expect(document.querySelector(".quitask")).toBeNull();
  });

  it("Quit closes the menu", async () => {
    await launch();
    btn("Menu").click();
    await settle();
    (document.querySelectorAll(".menu button")[2] as HTMLButtonElement).click();
    await settle();
    expect(document.querySelector(".menu")).toBeNull();
  });

  it("New chat from a new chat with text goes round the refused drafts", async () => {
    await launch();
    type("REFUSED-A");
    enter();
    await settle();
    btn("New chat").click();
    await settle();
    type("TYPED-B");
    fake.sends[0].reject("busy");
    await settle();
    btn("New chat").click();
    await settle();
    expect(box().value).toBe("REFUSED-A");
    btn("New chat").click();
    await settle();
    expect(box().value).toBe("TYPED-B");
  });

  it("the lightbox reads the original after another chat is deleted", async () => {
    fake.userImages = ["/d/attachments/one.png"];
    await launch();
    await openRow();
    handlers.deleted("someone-else");
    await settle();
    (document.querySelector(".imgbtn") as HTMLButtonElement).click();
    await settle();
    expect(fake.imageArgs.at(-1)).toEqual(["/d/attachments/one.png", undefined]);
  });
});
it("handles late controls without a selector list", async () => {
  await launch()
  await openRow()
  const root = document.querySelector(".dock")!
  const btn = document.createElement("button")
  btn.innerHTML = "<svg></svg>"
  root.append(btn)
  for (const target of [btn.querySelector("svg")!, btn]) {
    expect(target.dispatchEvent(new MouseEvent("mousedown",{bubbles:true,cancelable:true}))).toBe(false)
  }
  btn.className = "copy"
  expect(btn.dispatchEvent(new MouseEvent("mousedown",{bubbles:true,cancelable:true}))).toBe(false)
  btn.dataset.focus = "native"
  expect(btn.dispatchEvent(new MouseEvent("mousedown",{bubbles:true,cancelable:true}))).toBe(true)
})

it("ime_escape_keeps_search", async () => {
  await launch()
  await openHistory()
  const search = document.querySelector(".hist input")!
  search.dispatchEvent(new KeyboardEvent("keydown",{key:"Escape",isComposing:true,bubbles:true}))
  await settle()
  expect(document.activeElement).toBe(search)
})
it("ignores an old original after reopening the same thumbnail", async () => {
  fake.userImages = ["/d/attachments/one.png"]
  await launch()
  await openRow()
  const gates: ReturnType<typeof deferred<string>>[] = []
  fake.imageGate = gates
  const preview = () => document.querySelector<HTMLButtonElement>(".imgbtn")!.click()
  preview()
  await settle()
  document.querySelector<HTMLButtonElement>(".lb .x")!.click()
  await settle()
  preview()
  await settle()
  expect(gates).toHaveLength(2)
  gates[0].resolve("data:stale")
  await settle()
  expect(document.querySelector(".lb img")?.getAttribute("src")).not.toBe("data:stale")
  gates[1].resolve("data:latest")
  await settle()
  expect(document.querySelector(".lb img")?.getAttribute("src")).toBe("data:latest")
})
it("reopens a running turn without replaying an unacknowledged send", async () => {
  fake.oldRunning = true
  fake.lease = {epoch:2,snapshot:{active:"c-old",saved:true,pending:true,unsent:[],
    selection:[1,3],drafts:[["c-old",{text:"draft",atts:[],incomplete:false}]]}}
  await launch()
  await settle()
  expect(fake.sendPrompt).not.toHaveBeenCalled()
  expect(fake.cancelPrompt).not.toHaveBeenCalled()
  expect(fake.openConversation).toHaveBeenLastCalledWith("c-old")
  expect(box().value).toBe("draft")
  expect([box().selectionStart,box().selectionEnd]).toEqual([1,3])
  expect(document.querySelector(".lb,.picker,.hist")).toBeNull()
  document.querySelector<HTMLButtonElement>(".send")!.click()
  expect(fake.cancelPrompt).toHaveBeenLastCalledWith("c-old",41)
})

it("checkpoints only the new draft during an outstanding send", async () => {
  await launch()
  type("submitted")
  enter()
  type("later")
  await settle()
  const s = fake.saveRecovery.mock.calls.at(-1)![2]
  expect(s.pending).toBe(true)
  expect(s.drafts.find(([id]) => id === s.active)?.[1].text).toBe("later")
  expect(JSON.stringify(s)).not.toContain("submitted")
})

it("moves focus out of History before another layer replaces it", async () => {
  await launch()
  await openHistory()
  const search = document.querySelector(".hist input")!
  expect(document.activeElement).toBe(search)
  let stillMounted = false
  box().addEventListener("focus", () => { stillMounted = search.isConnected }, { once: true })
  search.dispatchEvent(new KeyboardEvent("keydown", { key: "M", code: "KeyM", ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }))
  await settle()
  expect(document.querySelector(".picker")).not.toBeNull()
  expect(stillMounted).toBe(true)
  expect(search.isConnected).toBe(false)
  expect(document.activeElement).toBe(box())
})

it("keeps recovered drafts when the user types before the restore finishes", async () => {
  const draft = (text: string) => ({ text, atts: [], incomplete: false })
  fake.lease = { epoch: 2, snapshot: { active: "c-lost", saved: false, pending: false, unsent: ["c-other"],
    selection: [0, 0], drafts: [["c-lost", draft("recovered")], ["c-other", draft("other")]] } }
  fake.leaseGate = deferred<void>()
  await launch()
  type("typed first")
  fake.leaseGate.resolve()
  await settle()
  expect(box().value).toBe("typed first")
  await settle()
  const s = fake.saveRecovery.mock.calls.at(-1)![2]
  const texts = Object.fromEntries(s.drafts.map(([id, d]) => [id, d.text]))
  expect(texts["c-lost"]).toBe("recovered")
  expect(texts["c-other"]).toBe("other")
  expect(s.unsent).toEqual(expect.arrayContaining(["c-lost", "c-other"]))
})

it("/resume opens the history list and leaves no text behind", async () => {
  await launch()
  box().focus()
  type("/res")
  await settle()
  const item = [...document.querySelectorAll<HTMLElement>(".ac .aci")].find(e => e.textContent?.includes("/resume"))
  expect(item).toBeDefined()
  item!.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true }))
  await settle()
  expect(document.querySelector(".hist")).not.toBeNull()
  expect(document.activeElement).toBe(document.querySelector(".hist input"))
  expect(box().value).toBe("")
  expect(fake.sendPrompt).not.toHaveBeenCalled()
})

describe("renaming a chat from its title", () => {
  const name = () => document.querySelector<HTMLElement>(".head .ctitle")!
  const field = () => document.querySelector<HTMLInputElement>(".head input.ctedit")
  const edit = async () => { name().dispatchEvent(new MouseEvent("dblclick", { bubbles: true, detail: 2 })); await settle() }
  const write = (v: string) => { field()!.value = v; field()!.dispatchEvent(new Event("input", { bubbles: true })); flushSync() }
  const press = (key: string, o = {}) => field()!.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...o }))
  const open = async () => { fake.list = [OLD]; fake.title = "old name"; await launch(); await openRow() }
  afterEach(() => { fake.title = undefined })

  it("a double-click edits the name, Enter saves it and returns to the editor", async () => {
    await open()
    expect(name().textContent).toBe("old name")
    await edit()
    expect(document.activeElement).toBe(field())
    expect(field()!.value).toBe("old name")
    expect([field()!.selectionStart, field()!.selectionEnd]).toEqual([0, 8])
    write("  my   plan ")
    press("Enter")
    await settle()
    expect(fake.renameConversation.mock.calls).toEqual([["c-old", "my plan"]])
    expect(field()).toBeNull()
    expect(name().textContent).toBe("my plan")
    expect(document.activeElement).toBe(box())
  })
  it("Esc drops the edit and leaves the dock open; an unchanged name is not written", async () => {
    await open()
    await edit()
    write("other")
    press("Escape")
    await settle()
    expect(field()).toBeNull()
    expect(name().textContent).toBe("old name")
    expect(document.activeElement).toBe(box())
    await edit()
    press("Enter")
    await settle()
    expect(fake.renameConversation).not.toHaveBeenCalled()
  })
  it("an Enter that ends an input method's word does not save", async () => {
    await open()
    await edit()
    write("tie")
    press("Enter", { isComposing: true })
    await settle()
    expect(field()).not.toBeNull()
    expect(fake.renameConversation).not.toHaveBeenCalled()
  })
  it("leaving the field saves, without taking the keyboard back", async () => {
    await open()
    await edit()
    write("by blur")
    btn("Chat history").click()
    await settle()
    expect(fake.renameConversation.mock.calls).toEqual([["c-old", "by blur"]])
    expect(document.activeElement).toBe(document.querySelector(".hist input"))
  })
  it("a new chat meanwhile saves the name to the chat it was typed for", async () => {
    await open()
    await edit()
    write("kept")
    btn("New chat").click()
    await settle()
    expect(fake.renameConversation.mock.calls).toEqual([["c-old", "kept"]])
    expect(name().textContent).toBe("New chat")
    expect(document.activeElement).toBe(box())
    await edit() // nothing to rename in an unsent chat
    expect(field()).toBeNull()
  })
  it("an empty name asks Rust for the automatic one, and a refused name goes back", async () => {
    await open()
    await edit()
    write("  ")
    press("Enter")
    await settle()
    expect(fake.renameConversation).toHaveBeenLastCalledWith("c-old", "")
    handlers.updated({ ...OLD, title: "old question" })
    await settle()
    expect(name().textContent).toBe("old question")
    fake.renameConversation.mockRejectedValueOnce("history_failed")
    await edit()
    write("refused")
    press("Enter")
    await settle()
    expect(name().textContent).toBe("old question")
    expect(document.querySelector(".toast")?.textContent).toContain("Could not save the change")
  })
  it("a list entry read before the rename does not bring the old name back", async () => {
    await open()
    handlers.updated({ ...OLD, title: "mine", title_rev: 2 })
    handlers.updated({ ...OLD, title: "old name", title_rev: 1 })
    await settle()
    expect(name().textContent).toBe("mine")
    expect(document.querySelector(".recent .chip")?.textContent).toContain("mine")
  })
  it("hiding the dock saves the name", async () => {
    await open()
    await edit()
    write("hidden")
    handlers.hidden(null)
    await settle()
    expect(fake.renameConversation.mock.calls).toEqual([["c-old", "hidden"]])
    expect(field()).toBeNull()
  })
  it("Update saves the name being typed before the app may quit", async () => {
    await open()
    handlers.update({ state: "available", version: "9.0.0", kind: "in_app" })
    await settle()
    await edit()
    write("before update")
    fake.calls = []
    fake.renameConversation.mockImplementationOnce(async () => { await tick(); fake.calls.push("rename") })
    document.querySelector<HTMLButtonElement>(".uband .ugo")!.click()
    await settle()
    await settle()
    expect(fake.calls).toEqual(["rename", "install"])
  })
  it("a name that cannot be saved stops the update and stays in the field", async () => {
    await open()
    handlers.update({ state: "available", version: "9.0.0", kind: "in_app" })
    await settle()
    await edit()
    write("disk full")
    fake.calls = []
    fake.renameConversation.mockRejectedValueOnce("history_failed")
    document.querySelector<HTMLButtonElement>(".uband .ugo")!.click()
    await settle()
    await settle()
    expect(fake.calls).toEqual([])
    expect(field()!.value).toBe("disk full")
    expect(document.activeElement).toBe(field())
    expect(document.querySelector(".uerr")).toBeNull() // the toast says it
    press("Enter") // it can be saved again
    await settle()
    expect(fake.renameConversation).toHaveBeenLastCalledWith("c-old", "disk full")
    expect(name().textContent).toBe("disk full")
  })
  it("a click while the name is still being saved waits for that save", async () => {
    await open()
    handlers.update({ state: "available", version: "9.0.0", kind: "in_app" })
    await settle()
    await edit()
    write("slow disk")
    fake.calls = []
    const d = deferred<void>()
    fake.renameConversation.mockImplementationOnce(() => d.promise)
    press("Enter")
    document.querySelector<HTMLButtonElement>(".uband .ugo")!.click()
    await settle()
    expect(fake.calls).toEqual([])
    d.resolve()
    await settle()
    expect(fake.calls).toEqual(["install"])
  })
  it("no name can be typed while an update takes the app down; a refused update gives it back", async () => {
    await open()
    handlers.update({ state: "available", version: "9.0.0", kind: "in_app" })
    await settle()
    fake.install = deferred<void>()
    document.querySelector<HTMLButtonElement>(".uband .ugo")!.click()
    await settle()
    await edit()
    expect(field()).toBeNull()
    fake.install.reject("busy")
    fake.install = null
    await settle()
    await edit()
    expect(field()).not.toBeNull()
  })
  it("a second click on Update neither asks twice nor lets a name be typed", async () => {
    await open()
    handlers.update({ state: "available", version: "9.0.0", kind: "in_app" })
    await settle()
    await edit()
    write("first")
    fake.calls = []
    const d = deferred<void>()
    fake.renameConversation.mockImplementationOnce(() => d.promise)
    fake.install = deferred<void>()
    const go = () => document.querySelector<HTMLButtonElement>(".uband .ugo")!.click()
    go()
    go()
    await settle()
    await edit() // the save is still under way
    expect(field()).toBeNull()
    d.resolve()
    await settle()
    go()
    await settle()
    expect(fake.calls).toEqual(["install"])
    await edit()
    expect(field()).toBeNull()
    fake.install = null
  })
  it("Quit in the menu saves the name and takes no new one; a quit put off gives it back", async () => {
    await open()
    await edit()
    write("by quit")
    btn("Menu").click()
    await settle()
    const quit = [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.textContent === "Quit")!
    quit.click()
    await settle()
    expect(fake.renameConversation.mock.calls).toEqual([["c-old", "by quit"]])
    expect(fake.quitApp).toHaveBeenLastCalledWith(false)
    await edit()
    expect(field()).toBeNull()
    handlers.quitBlocked(1)
    await settle()
    await edit()
    expect(field()).not.toBeNull()
  })
  it("Quit works while an update downloads", async () => {
    await open()
    handlers.update({ state: "available", version: "9.0.0", kind: "in_app" })
    await settle()
    fake.install = deferred<void>()
    document.querySelector<HTMLButtonElement>(".uband .ugo")!.click()
    await settle()
    handlers.update({ state: "downloading", version: "9.0.0", percent: 5 })
    btn("Menu").click()
    await settle()
    ;[...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.textContent === "Quit")!.click()
    await settle()
    fake.install = null
    expect(fake.quitApp).toHaveBeenLastCalledWith(false)
  })
  it("a quit answer waiting for the name's save has no question left to dismiss", async () => {
    await open()
    handlers.quitBlocked(1)
    await settle()
    await edit()
    write("slow")
    const d = deferred<void>()
    fake.renameConversation.mockImplementationOnce(() => d.promise)
    btn("Quit anyway").click()
    await settle()
    expect(document.querySelector(".quitask")).toBeNull()
    expect(fake.quitApp).not.toHaveBeenCalled()
    d.reject("history_failed")
    await settle()
    await settle()
    expect(fake.quitApp).not.toHaveBeenCalled() // the app stays, and so does the question
    expect(document.querySelector(".quitask")).not.toBeNull()
    expect(field()!.value).toBe("slow")
  })
  it("a save that never answers gives up after 3 s and holds no later Quit", async () => {
    await open()
    await edit()
    write("stuck")
    fake.renameConversation.mockImplementationOnce(() => new Promise(() => {}))
    const menuQuit = async () => {
      btn("Menu").click()
      await settle()
      return [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.textContent === "Quit")!
    }
    const quit = async () => (await menuQuit()).click()
    const item = await menuQuit()
    vi.useFakeTimers()
    try {
      item.click()
      await vi.advanceTimersByTimeAsync(3100)
    } finally {
      vi.useRealTimers()
    }
    await settle()
    expect(fake.quitApp).not.toHaveBeenCalled()
    expect(field()!.value).toBe("stuck")
    press("Escape") // the name is given up
    await settle()
    await quit()
    await settle()
    expect(fake.quitApp).toHaveBeenLastCalledWith(false)
  })
  it("a quit put off before Update was answered leaves the title editable", async () => {
    await open()
    handlers.update({ state: "available", version: "9.0.0", kind: "in_app" })
    await settle()
    fake.install = deferred<void>()
    document.querySelector<HTMLButtonElement>(".uband .ugo")!.click()
    await settle()
    handlers.quitBlocked(1)
    await settle()
    fake.install.resolve()
    fake.install = null
    await settle()
    btn("Stay open").click()
    await settle()
    await edit()
    expect(field()).not.toBeNull()
  })
  it("no name is typed while an update downloads, also after the page was reloaded", async () => {
    await open()
    handlers.update({ state: "downloading", version: "9.0.0", percent: 5 })
    await settle()
    await edit()
    expect(field()).toBeNull()
  })
  it("a name takes 60 characters, whatever they are", async () => {
    await open()
    await edit()
    write("😀".repeat(70))
    expect([...field()!.value].length).toBe(60)
  })
  it("the keyboard can start it from the title", async () => {
    await open()
    name().focus()
    name().click() // what Enter or Space does: a click with detail 0
    await settle()
    expect(document.activeElement).toBe(field())
  })
})

describe("collapsing the dock to a rail", () => {
  const head = () => [...document.querySelectorAll<HTMLButtonElement>(".head button")].map((b) => b.getAttribute("aria-label"))
  it("puts collapse first and the clock history icon beside new chat and settings", async () => {
    await launch()
    expect(head()).toEqual(["Collapse dock", "New chat", "Chat history", "Menu"])
    expect(document.querySelector(".history-toggle svg circle")).not.toBeNull() // a clock, not the old menu bars
  })
  it("collapses without losing the draft and expands back to the same chat", async () => {
    await launch()
    box().focus()
    type("draft to keep")
    btn("Collapse dock").click()
    await settle()
    expect(fake.collapse).toHaveBeenCalledWith(true)
    expect(document.querySelector(".dock.collapsed")).not.toBeNull()
    expect(document.querySelector(".rail")).not.toBeNull()
    // The rail itself holds the keyboard, so no button shows a focus ring after a mouse click.
    expect(document.activeElement).toBe(document.querySelector(".rail"))
    expect(box().value).toBe("draft to keep")
    btn("Expand dock").click()
    await settle()
    expect(fake.collapse).toHaveBeenLastCalledWith(false)
    expect(document.querySelector(".dock.collapsed")).toBeNull()
    expect(document.activeElement).toBe(box())
    expect(box().value).toBe("draft to keep")
  })
  it("stays expanded when the window refuses to shrink", async () => {
    fake.collapse.mockRejectedValueOnce("no_monitor")
    await launch()
    btn("Collapse dock").click()
    await settle()
    expect(document.querySelector(".dock.collapsed")).toBeNull()
    expect(document.activeElement).not.toBe(document.body)
  })
  it("rail history button expands the dock and opens the list", async () => {
    await launch()
    btn("Collapse dock").click()
    await settle()
    document.querySelector<HTMLButtonElement>('.rail button[aria-label="Chat history"]')!.click()
    await settle()
    expect(document.querySelector(".dock.collapsed")).toBeNull()
    expect(document.querySelector(".hist")).not.toBeNull()
    expect(document.activeElement).toBe(document.querySelector(".hist input"))
  })
  it("double-clicking the rail's empty space expands the dock", async () => {
    await launch()
    btn("Collapse dock").click()
    await settle()
    document.querySelector(".rail")!.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, detail: 2 }))
    await settle()
    expect(fake.collapse).toHaveBeenLastCalledWith(false)
    expect(document.querySelector(".dock.collapsed")).toBeNull()
    expect(document.activeElement).toBe(box())
  })
  it("a double-click on a rail button does only what the button does", async () => {
    await launch()
    btn("Collapse dock").click()
    await settle()
    const hist = document.querySelector<HTMLButtonElement>('.rail button[aria-label="Chat history"]')!
    hist.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, detail: 2 }))
    await settle()
    expect(fake.collapse).toHaveBeenLastCalledWith(true) // the dblclick alone did not expand
  })
  it("the agent icon at the foot of the rail expands the dock", async () => {
    await launch()
    btn("Collapse dock").click()
    await settle()
    document.querySelector<HTMLButtonElement>(".rail button.railagent")!.click()
    await settle()
    expect(fake.collapse).toHaveBeenLastCalledWith(false)
    expect(document.querySelector(".dock.collapsed")).toBeNull()
    expect(document.activeElement).toBe(box())
  })
  /** A mouse press as WebKit sends it: the page moved under the pointer, so each one has detail 1. */
  const pressAt = (el: Element, screenX: number) => {
    for (const type of ["pointerdown", "mousedown", "pointerup", "mouseup", "click"])
      el.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, detail: 1, screenX, screenY: 800 }))
  }
  const headHistory = () => document.querySelector('.head button[aria-label="Chat history"]')!
  it("the second press of a double-click that opened the dock does not press what is now under it", async () => {
    await launch()
    btn("Collapse dock").click()
    await settle()
    pressAt(document.querySelector(".rail button.railagent")!, 674)
    await settle()
    expect(document.querySelector(".dock.collapsed")).toBeNull()
    pressAt(headHistory(), 674)
    await settle()
    expect(document.querySelector(".hist")).toBeNull()
    pressAt(headHistory(), 600) // a press somewhere else is meant
    await settle()
    expect(document.querySelector(".hist")).not.toBeNull()
  })
  it("when the window refuses to open, pressing the rail again at once tries again", async () => {
    await launch()
    btn("Collapse dock").click()
    await settle()
    fake.collapse.mockRejectedValueOnce("no_monitor")
    pressAt(document.querySelector(".rail button.railagent")!, 674)
    await settle()
    expect(document.querySelector(".dock.collapsed")).not.toBeNull()
    pressAt(document.querySelector(".rail button.railagent")!, 674)
    await settle()
    expect(document.querySelector(".dock.collapsed")).toBeNull()
  })
  it("moves the keyboard to the editor before the rail is removed", async () => {
    await launch()
    btn("Collapse dock").click()
    await settle()
    const icon = document.querySelector<HTMLButtonElement>(".rail button.railagent")!
    icon.focus()
    let railThere: boolean | null = null
    box().addEventListener("focus", () => { railThere ??= !!document.querySelector(".rail") })
    icon.click()
    await settle()
    expect(railThere).toBe(true)
    expect(document.querySelector(".rail")).toBeNull()
    expect(document.activeElement).toBe(box())
  })
  it("rail new chat expands and starts a fresh chat", async () => {
    await launch()
    await openRow()
    type("something")
    btn("Collapse dock").click()
    await settle()
    document.querySelector<HTMLButtonElement>('.rail button[aria-label="New chat"]')!.click()
    await settle()
    expect(document.querySelector(".dock.collapsed")).toBeNull()
    expect(box().value).toBe("")
    expect(document.activeElement).toBe(box())
  })
})

describe("scrolling with the conversation", () => {
  const chatBox = () => {
    const el = document.querySelector<HTMLElement>(".chat")!
    // jsdom has no layout: a long transcript whose reader sits far above the end.
    Object.defineProperty(el, "scrollHeight", { configurable: true, get: () => 1000 })
    Object.defineProperty(el, "clientHeight", { configurable: true, get: () => 400 })
    return el
  }
  it("sending a message always shows it, even when the reader had scrolled up", async () => {
    await launch()
    const el = chatBox()
    el.scrollTop = 100
    type("new question")
    enter()
    await settle()
    expect(el.scrollTop).toBe(1000)
  })
  it("a reply that streams in does not pull a reader who scrolled up back down", async () => {
    await launch()
    const el = chatBox()
    type("question")
    enter()
    fake.sends[0].resolve(1)
    await settle()
    const conv = fake.sendPrompt.mock.calls[0][0]
    el.scrollTop = 100
    handlers.agent({ type: "text_delta", conv_id: conv, text: "partial answer" })
    await new Promise((r) => setTimeout(r, 50)) // events are applied once per animation frame
    await settle()
    expect(document.body.textContent).toContain("partial answer") // it really streamed in
    expect(el.scrollTop).toBe(100)
  })
})

describe("review fixes for the rail and sending", () => {
  const collapsed = () => document.querySelector(".dock.collapsed")
  it("moves the keyboard to the rail before the editor is hidden", async () => {
    await launch()
    box().focus()
    const seen: (Element | null)[] = []
    new MutationObserver(() => { if (collapsed() && !seen.length) seen.push(document.activeElement) })
      .observe(document.querySelector(".dock")!, { attributes: true, attributeFilter: ["class"] })
    btn("Collapse dock").click()
    await settle()
    expect(seen[0]).toBe(document.querySelector(".rail"))
  })
  it("a reloaded page that finds the dock collapsed holds the keyboard on the rail", async () => {
    fake.startCollapsed = true
    await launch()
    await settle()
    expect(collapsed()).not.toBeNull()
    expect(document.activeElement).toBe(document.querySelector(".rail"))
  })
  it("tray Settings while collapsed expands the dock and shows the panel", async () => {
    await launch()
    btn("Collapse dock").click()
    await settle()
    handlers.settings(undefined)
    await settle()
    expect(collapsed()).toBeNull()
    expect(document.querySelector(".settings")).not.toBeNull()
    expect(document.activeElement).toBe(document.querySelector(".settings"))
  })
  it("a blocked quit while collapsed expands the dock so its buttons can be pressed", async () => {
    await launch()
    btn("Collapse dock").click()
    await settle()
    handlers.quitBlocked(2)
    await settle()
    expect(collapsed()).toBeNull()
    expect(document.querySelector(".quitask")).not.toBeNull()
  })
  it("the model shortcut while collapsed expands the dock and opens the picker", async () => {
    await launch()
    btn("Collapse dock").click()
    await settle()
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "M", code: "KeyM", ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }))
    await settle()
    expect(collapsed()).toBeNull()
    expect(document.querySelector(".picker")).not.toBeNull()
  })
  it("a refused send puts the reader back where they were", async () => {
    await launch()
    const el = document.querySelector<HTMLElement>(".chat")!
    Object.defineProperty(el, "scrollHeight", { configurable: true, get: () => 1000 })
    Object.defineProperty(el, "clientHeight", { configurable: true, get: () => 400 })
    el.scrollTop = 100
    type("will be refused")
    enter()
    await settle()
    expect(el.scrollTop).toBe(1000)
    fake.sends[0].reject("busy")
    await settle()
    expect(el.scrollTop).toBe(100)
  })
})

describe("showing the dock opens it fully", () => {
  it("a collapsed dock that is hidden and shown again comes back expanded, without asking Rust to resize", async () => {
    await launch();
    box().focus();
    type("draft stays");
    btn("Collapse dock").click();
    await settle();
    await settle();
    fake.collapse.mockClear();
    handlers.hidden(undefined);
    await settle();
    // Already whole while hidden, so the next show has nothing small to start from.
    expect(document.querySelector(".dock.collapsed")).toBeNull();
    expect(document.querySelector(".rail")).toBeNull();
    handlers.shown(undefined); // Rust gave the window its full width
    await settle();
    expect(document.querySelector(".dock.collapsed")).toBeNull();
    expect(document.querySelector(".rail")).toBeNull();
    expect(fake.collapse).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(box());
    expect(box().value).toBe("draft stays");
  });
});

describe("a dock that changes width when shown waits for its new glass", () => {
  it("stays unseen until the glass for the full width has arrived, then fades in", async () => {
    await launch();
    btn("Collapse dock").click();
    await settle();
    await settle();
    handlers.hidden(undefined);
    await settle();
    fake.glassGate = deferred<string | null>();
    handlers.shown(undefined);
    await settle();
    // The old glass is the rail's narrow crop: showing now would flash it stretched over the window.
    expect(document.querySelector(".dock.away")).not.toBeNull();
    fake.glassGate.resolve("data:image/png;base64,AAAA");
    await settle();
    expect(document.querySelector(".dock.away")).toBeNull();
    expect(document.activeElement).toBe(box());
  });
  it("an ordinary hide and show does not wait for anything", async () => {
    await launch();
    handlers.hidden(undefined);
    await settle();
    fake.glassGate = deferred<string | null>(); // never resolved
    handlers.shown(undefined);
    await settle();
    expect(document.querySelector(".dock.away")).toBeNull();
  });
});

describe("collapse and expand behave like hide and show", () => {
  const original = Element.prototype.animate;
  let animated: Element[];
  beforeEach(() => {
    animated = [];
    Element.prototype.animate = function (this: Element) { animated.push(this); return { cancel() {}, finished: Promise.resolve() } as unknown as Animation; } as typeof Element.prototype.animate;
  });
  afterEach(() => { Element.prototype.animate = original; });

  it("collapse: the content goes at once, the rail shows only once the window is narrow", async () => {
    await launch();
    await settle();
    let narrow!: () => void;
    fake.collapse.mockImplementationOnce(() => new Promise<52 | 420>((resolve) => { narrow = () => resolve(52); }));
    btn("Collapse dock").click();
    await settle();
    expect(document.querySelector(".dock.collapsed")).not.toBeNull(); // no slow fade-out in a still-wide window
    expect(document.querySelector(".rail:not(.ready)")).not.toBeNull(); // not drawn while the window is still wide
    animated.length = 0;
    narrow();
    await settle();
    expect(document.querySelector(".rail.ready")).not.toBeNull();
    expect(document.activeElement).toBe(document.querySelector(".rail"));
  });

  it("expand: wide first, then the content comes in the way it does on show", async () => {
    await launch();
    btn("Collapse dock").click();
    await settle();
    await settle();
    animated.length = 0;
    document.querySelector<HTMLButtonElement>('.rail button[aria-label="Expand dock"]')!.click();
    await settle();
    expect(fake.collapse).toHaveBeenLastCalledWith(false);
    expect(document.querySelector(".rail")).toBeNull();
    expect(document.querySelector(".dock.collapsed")).toBeNull();
    expect(animated.some((el) => el.classList.contains("head"))).toBe(true); // the show animation
    expect(document.activeElement).toBe(box());
  });
});

describe("message queue", () => {
  const conv = () => fake.sendPrompt.mock.calls[0][0] as string;
  async function running() {
    await launch();
    type("first");
    enter();
    fake.sends[0].resolve(1);
    await settle();
  }
  const ctrlEnter = () => { box().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", ctrlKey: true, bubbles: true, cancelable: true })); flushSync(); };
  const queued = () => [...document.querySelectorAll(".queue .qtext")].map((e) => e.textContent);
  it("Enter while the answer runs queues the message and sends it when the turn ends", async () => {
    await running();
    type("second");
    enter();
    await settle();
    expect(queued()).toEqual(["second"]);
    expect(box().value).toBe("");
    expect(fake.sendPrompt).toHaveBeenCalledTimes(1);
    handlers.agent({ type: "turn_end", conv_id: conv(), stop_reason: "end_turn" });
    await wait(50);
    await settle();
    expect(fake.sendPrompt).toHaveBeenCalledTimes(2);
    expect(fake.sendPrompt.mock.calls[1][2]).toBe("second");
    expect(queued()).toEqual([]);
  });
  it("a hidden dock, which draws no frames, still sends the next queued message", async () => {
    await running();
    type("second");
    enter();
    await settle();
    handlers.hidden(undefined);
    vi.stubGlobal("requestAnimationFrame", () => 0);
    try {
      handlers.agent({ type: "turn_end", conv_id: conv(), stop_reason: "end_turn" });
      await wait(300);
      await settle();
      expect(fake.sendPrompt).toHaveBeenCalledTimes(2);
      expect(fake.sendPrompt.mock.calls[1][2]).toBe("second");
    } finally {
      vi.unstubAllGlobals();
    }
  });
  it("a Stop or an error pauses the queue and keeps its messages", async () => {
    await running();
    type("second");
    enter();
    handlers.agent({ type: "turn_end", conv_id: conv(), stop_reason: "cancelled" });
    await wait(50);
    await settle();
    expect(fake.sendPrompt).toHaveBeenCalledTimes(1);
    expect(queued()).toEqual(["second"]);
    expect(document.querySelector(".queue.paused")).not.toBeNull();
    btn("Resume").click();
    await settle();
    expect(fake.sendPrompt).toHaveBeenCalledTimes(2);
  });
  it("Ctrl+Enter sends the typed message into the running answer", async () => {
    await running();
    type("also this");
    ctrlEnter();
    await settle();
    expect(fake.steerPrompt).toHaveBeenCalledWith(conv(), "also this", "also this", [], { id: expect.any(String), at: [0, 0], agent: expect.any(String), turn: 1 });
    expect(queued()).toEqual([]);
    const shown = [...document.querySelectorAll(".msg")].map((m) => m.textContent?.trim());
    expect(shown.indexOf("also this")).toBeGreaterThan(shown.indexOf("first"));
  });
  it("a message sent into the answer shows below what the agent had done, and the rest below it", async () => {
    await running();
    handlers.agent({ type: "text_delta", conv_id: conv(), text: "BEFORE." });
    await wait(50);
    type("also this");
    ctrlEnter();
    await settle();
    handlers.agent({ type: "text_delta", conv_id: conv(), text: "AFTER" });
    await wait(50);
    await settle();
    const all = document.querySelector(".chat")!.textContent!;
    const at = ["first", "BEFORE.", "also this", "AFTER"].map((x) => all.indexOf(x));
    expect(at.every((x) => x >= 0)).toBe(true);
    expect(at).toEqual([...at].sort((a, b) => a - b));
    expect(fake.steerPrompt.mock.calls.at(-1)![4].at).toEqual([7, 0]);
  });
  it("Ctrl+Enter with nothing typed sends the first queued message now, and a row's button sends that one", async () => {
    await running();
    type("one"); enter();
    type("two"); enter();
    type("three"); enter();
    await settle();
    ctrlEnter();
    await settle();
    expect(fake.steerPrompt.mock.calls.map((c) => c[1])).toEqual(["one"]);
    const rows = [...document.querySelectorAll(".queue .qrow")];
    (rows[1].querySelector('button[aria-label^="Send now"]') as HTMLButtonElement).click();
    await settle();
    expect(fake.steerPrompt.mock.calls.map((c) => c[1])).toEqual(["one", "three"]);
    expect(queued()).toEqual(["two"]);
  });
  it("a message the agent cannot take now goes back to the front of the queue", async () => {
    await running();
    type("later"); enter();
    fake.steerResult = Promise.reject("failed");
    type("now"); ctrlEnter();
    await settle();
    fake.steerResult = null;
    expect(queued()).toEqual(["now", "later"]);
    expect(document.body.textContent).toContain("stays queued");
  });
  it("a message refused after a Stop waits for the user instead of starting a new turn", async () => {
    await running();
    let refuse = (_: string) => {};
    fake.steerResult = new Promise((_, no) => (refuse = no));
    type("too late"); ctrlEnter();
    await settle();
    fake.steerResult = null;
    const sends = fake.sendPrompt.mock.calls.length;
    handlers.agent({ type: "turn_end", conv_id: conv(), stop_reason: "cancelled" });
    await wait(50);
    refuse("no_turn");
    await settle();
    expect(fake.sendPrompt).toHaveBeenCalledTimes(sends);
    expect(queued()).toEqual(["too late"]);
    expect(document.querySelector(".queue.paused")).not.toBeNull();
  });
  it("stopping a first send that was not acknowledged leaves no running answer, whatever is refused first", async () => {
    await launch();
    type("first");
    enter();
    let refuse = (_: string) => {};
    fake.steerResult = new Promise((_, no) => (refuse = no));
    type("second"); ctrlEnter();
    await settle();
    fake.steerResult = null;
    fake.sends[0].reject("stopped");
    await settle();
    refuse("no_turn");
    await settle();
    expect(document.querySelectorAll(".msg.ai")).toHaveLength(0);
    expect(box().value).toBe("first");
    expect(queued()).toEqual(["second"]);
    expect(fake.sendPrompt).toHaveBeenCalledTimes(1);
  });
  it("a refused message never goes to another agent by itself, only when the user sends it", async () => {
    await running();
    let refuse = (_: string) => {};
    fake.steerResult = new Promise((_, no) => (refuse = no));
    type("for the first agent"); ctrlEnter();
    await settle();
    fake.steerResult = null;
    handlers.agent({ type: "turn_end", conv_id: conv(), stop_reason: "end_turn" });
    await wait(50);
    await settle();
    const first = fake.steerPrompt.mock.calls.at(-1)![4].agent;
    const other = first === "claude" ? "Codex" : "Claude";
    (document.querySelector(".crow .chipbtn") as HTMLButtonElement).click();
    flushSync();
    ([...document.querySelectorAll(".agents .ag")].find((b) => b.textContent?.includes(other)) as HTMLButtonElement).click();
    await settle();
    await wait(50);
    refuse("no_turn");
    await settle();
    expect(fake.sendPrompt).toHaveBeenCalledTimes(1);
    expect(queued()).toEqual(["for the first agent"]);
    (document.querySelector('.queue .qrow button[aria-label^="Send now"]') as HTMLButtonElement).click();
    await settle();
    expect(fake.sendPrompt).toHaveBeenCalledTimes(2);
    expect(fake.sendPrompt.mock.calls[1][1]).toBe(other.toLowerCase());
  });
  it("a message refused before its turn failed out of sight stays paused too", async () => {
    await running();
    const id = conv();
    fake.steerResult = Promise.reject("unsupported");
    type("refused"); ctrlEnter();
    await settle();
    fake.steerResult = null;
    expect(document.querySelector(".queue.paused")).toBeNull();
    handlers.agent({ type: "error", conv_id: id, code: "crashed" });
    await settle();
    expect(document.querySelector(".queue.paused")?.textContent).toContain("refused");
  });
  it("a send with no reply in time is never repeated by itself", async () => {
    await running();
    fake.steerResult = Promise.reject("unconfirmed");
    type("maybe"); ctrlEnter();
    await settle();
    fake.steerResult = null;
    handlers.agent({ type: "turn_end", conv_id: conv(), stop_reason: "end_turn" });
    await wait(50);
    await settle();
    expect(fake.sendPrompt).toHaveBeenCalledTimes(1);
    expect(queued()).toEqual(["maybe"]);
  });
  it("a queued message the dock cannot send now keeps its row", async () => {
    await running();
    type("keep me"); enter();
    await settle();
    handlers.agent({ type: "turn_end", conv_id: conv(), stop_reason: "cancelled" });
    await wait(50);
    await settle();
    fake.switchGate = deferred();
    (document.querySelector(".crow .chipbtn") as HTMLButtonElement).click();
    flushSync();
    ([...document.querySelectorAll(".agents .ag")].find((b) => b.textContent?.includes("Claude")) as HTMLButtonElement).click();
    await settle();
    (document.querySelector('.queue .qrow button[aria-label^="Send now"]') as HTMLButtonElement).click();
    await settle();
    expect(fake.sendPrompt).toHaveBeenCalledTimes(1);
    expect(queued()).toEqual(["keep me"]);
    fake.switchGate = null;
  });
  it("Stop reaches the turn the agent started by itself, not the finished one", async () => {
    await running();
    handlers.agent({ type: "turn_end", conv_id: conv(), stop_reason: "end_turn" });
    handlers.agent({ type: "auto_turn", conv_id: conv(), agent: "claude" });
    await wait(50);
    await settle();
    (document.querySelector(".stop") as HTMLButtonElement ?? btn("Stop")).click();
    await settle();
    expect(fake.cancelPrompt.mock.calls.at(-1)!.slice(0, 2)).toEqual([conv(), null]);
  });
  it("sending into the answer never leaves the focus on a control that moves", async () => {
    await running();
    handlers.agent({ type: "text_delta", conv_id: conv(), text: "A." });
    handlers.agent({ type: "plan", conv_id: conv(), steps: [{ text: "x", state: "active" }] });
    await wait(50);
    await settle();
    type("queued"); enter();
    await settle();
    (document.querySelector(".msg.ai .act") as HTMLButtonElement).focus();
    (document.querySelector('.queue .qrow button[aria-label^="Send now"]') as HTMLButtonElement).click();
    await settle();
    expect(document.activeElement).not.toBe(document.body);
    expect(document.activeElement?.isConnected).toBe(true);
  });
  it("edit takes a queued message back into the composer and remove drops it", async () => {
    await running();
    type("one"); enter();
    type("two"); enter();
    await settle();
    let rows = [...document.querySelectorAll(".queue .qrow")];
    (rows[0].querySelector('button[aria-label="Edit"]') as HTMLButtonElement).click();
    await settle();
    expect(box().value).toBe("one");
    rows = [...document.querySelectorAll(".queue .qrow")];
    (rows[0].querySelector('button[aria-label="Remove from the queue"]') as HTMLButtonElement).click();
    await settle();
    expect(queued()).toEqual([]);
  });
  it("a refused message is taken back by itself, not one with the same text", async () => {
    await running();
    type("same"); ctrlEnter();
    await settle();
    fake.steerResult = Promise.reject("failed");
    type("same"); ctrlEnter();
    await settle();
    fake.steerResult = null;
    const users = [...document.querySelectorAll(".msg.me")].map((m) => m.textContent?.trim());
    expect(users.filter((u) => u === "same")).toHaveLength(1);
    expect(queued()).toEqual(["same"]);
  });
  it("background commands are listed for their own chat only", async () => {
    await running();
    handlers.agent({ type: "task", conv_id: conv(), id: "b1", kind: "shell", title: "Sleep 25", background: true, state: "running", detail: null });
    await wait(50);
    await settle();
    expect(document.querySelector(".bgtasks")?.textContent).toContain("Sleep 25");
    btn("New chat").click();
    await settle();
    expect(document.querySelector(".bgtasks")).toBeNull();
    // A command of the chat not on screen is kept for it, not shown here.
    handlers.agent({ type: "task", conv_id: conv(), id: "b2", kind: "shell", title: "Watch logs", background: true, state: "running", detail: null });
    await settle();
    expect(document.querySelector(".bgtasks")).toBeNull();
  });
});

