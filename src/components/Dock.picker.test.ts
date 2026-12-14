import { describe, it, expect, vi, beforeEach } from "vitest";
import { mount, flushSync, tick } from "svelte";
import catalogs from "./fixtures/catalogs.json";

// The dock against a fake Rust side: first launch (no saved choices), catalogs still loading.
const handlers: Record<string, (p: unknown) => void> = {};
let config: Record<string, unknown>;
vi.mock("$lib/api", async () => {
  const listen = (name: string) => (f: (p: unknown) => void) => { handlers[name] = f; return Promise.resolve(() => {}); };
  return {
    getConfig: () => Promise.resolve(config),
    setConfig: (c: Record<string, unknown>) => { config = c; return Promise.resolve(c); },
    hotkeyError: () => Promise.resolve(null),
    dockVisible: () => Promise.resolve(true),
    glassBackground: () => Promise.resolve(null),
    focusDock: () => Promise.resolve(),
    hideDock: () => Promise.resolve(),
    agentCatalog: (agent: string) => Promise.resolve({ agent, status: "loading", models: [], commands: [], skills: [], fetched_at: 0, cwd: "" }),
    onCatalogUpdated: listen("catalog"),
    onDockShown: listen("shown"),
    onDockHidden: listen("hidden"),
    onWallpaperChanged: listen("wall"),
    onAgentEvent: listen("agent"),
    onOpenSettings: listen("settings"),
    onHotkeyError: listen("hotkey"),
    onFilesDropped: listen("drop"),
    onDragState: listen("drag"),
    closeConversation: () => Promise.resolve(),
  };
});

// Browser APIs jsdom lacks.
globalThis.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} } as unknown as typeof ResizeObserver;
window.matchMedia = ((q: string) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
Element.prototype.animate = (() => ({ cancel() {}, finished: Promise.resolve() })) as unknown as typeof Element.prototype.animate;
Element.prototype.scrollIntoView = () => {};

const { default: Dock } = await import("./Dock.svelte");

async function settle() {
  for (let i = 0; i < 5; i++) { await tick(); await new Promise((r) => setTimeout(r, 0)); }
  flushSync();
}

async function firstLaunch(agent: string) {
  config = { hotkey_toggle: "Ctrl+Alt+A", dock_width: 420, language: "en", default_agent: "agy", default_cwd: "/w", last_agent: agent, choices: {} };
  document.body.innerHTML = "";
  mount(Dock, { target: document.body });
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
  beforeEach(() => { for (const k of Object.keys(handlers)) delete handlers[k]; });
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
