import { it, expect, vi, afterEach } from "vitest";
import { mount, unmount, flushSync } from "svelte";
import Welcome from "./Welcome.svelte";

let app: ReturnType<typeof mount> | null = null;
const hints = {
  claude: { command: "npm install -g @anthropic-ai/claude-code", url: null },
  codex: { command: "npm install -g @openai/codex", url: null },
  agy: { command: null, url: "https://antigravity.google/product/antigravity-cli" },
};
function render(props: Record<string, unknown>) {
  app = mount(Welcome, { target: document.body, props: { lang: "en", hints, checking: false, oncheck: vi.fn(), oncopy: vi.fn(), ...props } as never });
  flushSync();
}
afterEach(() => { if (app) unmount(app); app = null; document.body.innerHTML = ""; });

it("first launch with no CLI: a welcome with how to install each agent, click to copy", () => {
  const oncopy = vi.fn();
  render({ agents: ["claude", "codex", "agy"], oncopy });
  expect(document.querySelector("h2")!.textContent).toBe("Welcome to Edgemate");
  const rows = [...document.querySelectorAll<HTMLElement>(".wl-agent")];
  expect(rows.map((r) => r.dataset.agent)).toEqual(["claude", "codex", "agy"]);
  expect(rows.map((r) => r.querySelector(".wl-name")!.textContent)).toEqual(["Claude", "Codex", "Antigravity"]);
  expect(rows[0].textContent).toContain("Install with npm");
  expect(rows[2].textContent).toContain("Official download page");
  rows[1].querySelector<HTMLButtonElement>("button.hintcmd")!.click();
  expect(oncopy).toHaveBeenCalledWith("npm install -g @openai/codex");
  rows[2].querySelector<HTMLButtonElement>("button.hintcmd")!.click();
  expect(oncopy).toHaveBeenCalledWith("https://antigravity.google/product/antigravity-cli");
});

it("only the chosen agent missing: names it, no list of names", () => {
  render({ agents: ["codex"] });
  expect(document.querySelector("h2")!.textContent).toBe("Codex is not installed on this computer");
  expect(document.querySelector(".wl-name")).toBeNull();
  expect(document.querySelector("code")!.textContent).toBe("npm install -g @openai/codex");
});

it("Check again calls back once; while checking it says so and ignores presses, never disabled", () => {
  const oncheck = vi.fn();
  render({ agents: ["claude", "codex", "agy"], oncheck });
  const b = document.querySelector<HTMLButtonElement>("button.wl-check")!;
  expect(b.textContent).toBe("Check again");
  b.click();
  expect(oncheck).toHaveBeenCalledTimes(1);
  unmount(app!);
  document.body.innerHTML = "";
  render({ agents: ["claude", "codex", "agy"], oncheck, checking: true });
  const busy = document.querySelector<HTMLButtonElement>("button.wl-check")!;
  expect(busy.textContent).toBe("Checking…");
  expect(busy.disabled).toBe(false);
  expect(busy.getAttribute("aria-busy")).toBe("true");
  busy.click();
  expect(oncheck).toHaveBeenCalledTimes(1);
});

it("a hint not read yet shows no empty command", () => {
  render({ agents: ["claude"], hints: {} });
  expect(document.querySelector("button.hintcmd")).toBeNull();
  expect(document.querySelector("button.wl-check")).not.toBeNull();
});
