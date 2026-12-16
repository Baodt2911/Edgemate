import { it, expect, vi, afterEach } from "vitest";
import { mount, unmount, flushSync } from "svelte";
import Picker from "./Picker.svelte";

let app: ReturnType<typeof mount> | null = null;
afterEach(() => { if (app) unmount(app); app = null; document.body.innerHTML = ""; });
const cat = (agent: string, status: string) => ({ agent, status, models: [], commands: [], skills: [], fetched_at: 0, cwd: "" });

it("the chosen agent's missing CLI: the picker says how to check and how to install, click to copy", () => {
  const oncopy = vi.fn();
  app = mount(Picker, { target: document.body, props: {
    lang: "en", agent: "codex", choice: null, onagent: vi.fn(), onmodel: vi.fn(), oneffort: vi.fn(), oncopy,
    catalogs: { claude: cat("claude", "ready"), codex: cat("codex", "not_found"), agy: cat("agy", "ready") },
    hints: { codex: { command: "npm install -g @openai/codex", url: null } },
  } as never });
  flushSync();
  const note = document.querySelector<HTMLElement>(".pnote")!;
  expect(note.textContent).toContain("codex is not installed");
  expect(note.textContent).toContain("Install with npm");
  note.querySelector<HTMLButtonElement>("button.hintcmd")!.click();
  expect(oncopy).toHaveBeenCalledWith("npm install -g @openai/codex");
});

it("a focused install command that goes (the catalog became ready) leaves the focus on the picker, not lost", async () => {
  const props = $state({
    lang: "en", agent: "codex", choice: null, onagent: vi.fn(), onmodel: vi.fn(), oneffort: vi.fn(), oncopy: vi.fn(),
    catalogs: { claude: cat("claude", "ready"), codex: cat("codex", "not_found"), agy: cat("agy", "ready") } as Record<string, unknown>,
    hints: { codex: { command: "npm install -g @openai/codex", url: null } },
  });
  app = mount(Picker, { target: document.body, props: props as never });
  flushSync();
  document.querySelector<HTMLButtonElement>(".pnote button.hintcmd")!.focus();
  props.catalogs = { ...props.catalogs, codex: cat("codex", "ready") };
  flushSync();
  expect(document.querySelector(".pnote button.hintcmd")).toBeNull();
  expect(document.activeElement).toBe(document.querySelector(".picker"));
});
