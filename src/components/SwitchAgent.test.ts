import { describe, it, expect, afterEach } from "vitest";
import { mount, unmount, flushSync } from "svelte";
import SwitchAgent from "./SwitchAgent.svelte";

let apps: ReturnType<typeof mount>[] = [];
const props = () => ({ lang: "en", agent: "claude", quotas: [], providers: [], catalogs: { agy: null, codex: null, claude: null }, now: 1_800_000_000, running: false, onswitch: () => {} });
const render = () => {
  const host = document.createElement("div");
  document.body.appendChild(host);
  apps.push(mount(SwitchAgent, { target: host, props: props() as never }));
  flushSync();
  return host;
};
afterEach(() => { apps.forEach((a) => unmount(a)); apps = []; document.body.innerHTML = ""; });

describe("SwitchAgent menus", () => {
  it("opening_one_menu_closes_the_other", () => {
    const a = render();
    const b = render();
    a.querySelector<HTMLButtonElement>(".qswitch")!.click(); flushSync();
    expect(a.querySelector(".qmenu")).not.toBeNull();
    b.querySelector<HTMLButtonElement>(".qswitch")!.click(); flushSync();
    expect(b.querySelector(".qmenu")).not.toBeNull();
    expect(a.querySelector(".qmenu")).toBeNull();
  });
  it("closing_one_leaves_the_event_free_for_the_dock_esc_chain", () => {
    const a = render();
    a.querySelector<HTMLButtonElement>(".qswitch")!.click(); flushSync();
    window.dispatchEvent(new Event("edgemate:close-menus")); flushSync();
    expect(a.querySelector(".qmenu")).toBeNull();
  });
  it("opening_tells_the_window_with_its_own_element_as_detail", () => {
    const a = render();
    const seen: unknown[] = [];
    const f = (e: Event) => seen.push((e as CustomEvent).detail);
    window.addEventListener("edgemate:close-menus", f);
    a.querySelector<HTMLButtonElement>(".qswitch")!.click(); flushSync();
    window.removeEventListener("edgemate:close-menus", f);
    expect(seen.length).toBe(1);
    expect(seen[0]).toBeInstanceOf(HTMLElement);
  });
});
