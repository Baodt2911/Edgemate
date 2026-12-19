import { describe, it, expect, vi, afterEach } from "vitest";
import { mount, unmount, flushSync } from "svelte";
import ContextRing from "./ContextRing.svelte";
import type { ContextState } from "#lib/api";

const state = (o: Partial<ContextState> = {}): ContextState => ({ conv_id: "c", agent: "claude", used: 1299, window: 2000, compact_threshold: null, compacted: false, at: 0, ...o });
let app: ReturnType<typeof mount> | null = null;
function render(s: ContextState | null, onnew = () => {}) {
  app = mount(ContextRing, { target: document.body, props: { lang: "vi", state: s, agentName: "Claude", model: "Sonnet", onnew } });
  flushSync();
  return document.body.querySelector<HTMLElement>(".ring")!;
}
const open = () => { document.body.querySelector<HTMLButtonElement>(".ring")!.click(); flushSync(); };
afterEach(() => { if (app) unmount(app); app = null; document.body.innerHTML = ""; });

describe("ContextRing", () => {
  it("grey_without_numbers", () => {
    const r = render(null);
    expect(r.classList.contains("none")).toBe(true);
    expect(r.textContent).not.toMatch(/\d/);
  });
  it("red_over_85_with_percentage", () => {
    const r = render(state({ used: 1800 }));
    expect(r.classList.contains("bad")).toBe(true);
    expect(r.textContent).toContain("90");
  });
  it("popover_shows_tokens_left_and_new_chat_button", () => {
    const onnew = vi.fn();
    render(state(), onnew);
    expect(document.body.querySelector(".rpop")).toBeNull();
    open();
    const pop = document.body.querySelector(".rpop")!;
    expect(pop.querySelector(".rp-pct")!.textContent).toBe("64%");
    expect(pop.querySelector(".rp-h")!.textContent).toContain("Claude · Sonnet");
    expect(pop.querySelector<HTMLElement>(".ctx-bar i")!.style.width).toBe("64%");
    expect(pop.textContent).toContain("1.299 / 2.000 token");
    expect(pop.textContent).toContain("còn lại 701");
    pop.querySelector<HTMLButtonElement>("button.rnew")!.click();
    expect(onnew).toHaveBeenCalledTimes(1);
  });
  it("compacted_note_shown", () => {
    render(state({ compacted: true }));
    open();
    expect(document.body.querySelector(".rpop")!.textContent).toContain("Agent vừa tự nén cuộc trò chuyện");
  });
  it("threshold_note_shown", () => {
    render(state({ compact_threshold: 1600 }));
    open();
    expect(document.body.querySelector(".rpop")!.textContent).toContain("Agent tự nén khi đạt 1.600 token");
  });
});
