import { it, expect, vi, afterEach } from "vitest";
import { mount, unmount, flushSync } from "svelte";
import type { AppConfig, ProviderStatus } from "#lib/api";

vi.mock("#lib/api", () => ({
  setConfig: vi.fn(), chooseDefaultFolder: vi.fn(), setAutostart: vi.fn(), refreshProvider: vi.fn(() => new Promise(() => {})),
  logout: vi.fn(), setDockWidth: vi.fn(), setHotkey: vi.fn(), defaultHotkeys: vi.fn(() => Promise.resolve({})), setPermission: vi.fn(),
}));
const { default: Settings } = await import("./Settings.svelte");

const cfg = { hotkey_toggle: "Ctrl+Alt+A", dock_width: 420, language: "en", default_agent: "agy", default_cwd: "/home/u", last_agent: "claude",
  choices: {}, hotkey_new_chat: "Ctrl+N", hotkey_model: "Ctrl+Shift+M", glass_opacity: 100, show_quota: true, autostart: false,
  permissions: { claude: "full", codex: "full", agy: "full" } } as unknown as AppConfig;
const prov = (agent: ProviderStatus["agent"], o: Partial<ProviderStatus> = {}): ProviderStatus => ({ agent, auth_status: "signed_in", version: "1.2.3", plan: null, login: "idle", ...o });

let app: ReturnType<typeof mount> | null = null;
afterEach(() => { if (app) unmount(app); app = null; document.body.innerHTML = ""; });

it("a focused install command that goes while its CLI is read again leaves the focus on the panel; other cards keep theirs", () => {
  const props = $state({
    initialTab: "provider", lang: "en", cfg, bounds: { min_width: 320, max_width: 960 }, glassAvailable: true,
    providers: [prov("agy"), prov("codex", { auth_status: "not_found", version: null }), prov("claude")],
    hints: { codex: { command: "npm install -g @openai/codex", url: null } },
    onrecording: vi.fn(), onclose: vi.fn(), onconfig: vi.fn(), onprovider: vi.fn(), onlogin: vi.fn(), oncancel: vi.fn(), ontoast: vi.fn(),
  });
  app = mount(Settings, { target: document.body, props: props as never });
  flushSync();
  const hint = [...document.querySelectorAll<HTMLButtonElement>('.pcard[data-agent="codex"] button.hintcmd')].at(-1)!;
  hint.focus();
  // Another card changes: the focus stays.
  props.providers = [prov("agy", { auth_status: "loading" }), prov("codex", { auth_status: "not_found", version: null }), prov("claude")];
  flushSync();
  expect(document.activeElement).toBe(hint);
  // Its own card is read again: the command goes, the focus moves to the panel first.
  props.providers = [prov("agy"), prov("codex", { auth_status: "loading", version: null }), prov("claude")];
  flushSync();
  expect(hint.isConnected).toBe(false);
  expect(document.activeElement).toBe(document.querySelector(".settings"));
});
