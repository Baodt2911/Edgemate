import { describe, it, expect, vi, afterEach } from "vitest";
import { mount, unmount, flushSync } from "svelte";
import History from "./History.svelte";
import Recent from "./Recent.svelte";
import type { ConvSummary } from "#lib/api";

const now = Date.now();
const c = (id: string, agent: ConvSummary["agent"], ago = 0): ConvSummary => ({ id, title: "chat " + id, updated_at: now - ago, agent, running: false, unread: false });
let comp: ReturnType<typeof mount> | null = null;
afterEach(() => { if (comp) unmount(comp); comp = null; document.body.innerHTML = ""; });
const props = (items: ConvSummary[], extra = {}) => ({ lang: "en" as const, items, current: "", query: "", onquery() {}, onopen: vi.fn(), ondelete() {}, ondeleteall() {}, onmore: vi.fn(), ...extra });
const titles = () => [...document.querySelectorAll(".hist .row .title")].map((e) => e.textContent);

describe("History panel", () => {
  it("groups rows under day headings", () => {
    comp = mount(History, { target: document.body, props: props([c("a", "codex"), c("b", "claude", 3 * 86400_000)]) });
    expect([...document.querySelectorAll(".hist .grp")].map((e) => e.textContent)).toEqual(["Today", "This week"]);
  });
  it("filters by agent and shows every agent again on All", () => {
    comp = mount(History, { target: document.body, props: props([c("a", "codex"), c("b", "claude")]) });
    const chips = () => [...document.querySelectorAll<HTMLButtonElement>(".hist .filters button")];
    expect(chips().map((b) => b.textContent)).toEqual(["All", "Claude", "Codex", "Antigravity"]);
    chips()[1].click(); flushSync();
    expect(titles()).toEqual(["chat b"]);
    expect(chips()[1].getAttribute("aria-pressed")).toBe("true");
    chips()[0].click(); flushSync();
    expect(titles()).toEqual(["chat a", "chat b"]);
  });
  it("marks a running chat and an unread one with a named dot beside the time", () => {
    const items = [{ ...c("a", "codex"), running: true, unread: true }, { ...c("b", "claude"), unread: true }, c("d", "agy")];
    comp = mount(History, { target: document.body, props: props(items) });
    const dots = [...document.querySelectorAll(".hist .open")].map((row) => {
      expect(row.querySelector(".time")).not.toBeNull();
      return [...row.querySelectorAll(".dot")].map((d) => [d.className, d.getAttribute("role"), d.getAttribute("aria-label"), d.getAttribute("title")]);
    });
    expect(dots).toEqual([[["dot run", "img", "Replying", "Replying"]], [["dot unread", "img", "New reply", "New reply"]], []]);
  });
  it("asks for more rows when the filter leaves too few to scroll", () => {
    const onmore = vi.fn();
    comp = mount(History, { target: document.body, props: props([c("a", "codex")], { onmore, hasMore: true }) });
    document.querySelectorAll<HTMLButtonElement>(".hist .filters button")[1].click(); flushSync();
    expect(onmore).toHaveBeenCalled();
  });
});

describe("Recent row", () => {
  it("shows the eight newest chats, marks the open one and opens on click", () => {
    const onopen = vi.fn();
    const items = [..."abcdefghi"].map((id, i) => c(id, "codex", i * 1000));
    comp = mount(Recent, { target: document.body, props: { lang: "en", items, current: "b", onopen, safe: () => null } });
    const chips = [...document.querySelectorAll<HTMLButtonElement>(".recent .chip")];
    expect(chips.map((x) => x.textContent?.trim())).toEqual([..."abcdefgh"].map((id) => "chat " + id));
    expect(chips[1].getAttribute("aria-current")).toBe("true");
    chips[2].click();
    expect(onopen).toHaveBeenCalledWith("c");
  });
  it("marks only the running chats, on the agent's own dot, with a name", () => {
    comp = mount(Recent, { target: document.body, props: { lang: "en", items: [{ ...c("a", "codex"), running: true }, { ...c("b", "codex"), unread: true }], current: "", onopen() {}, safe: () => null } });
    const [run, other] = [...document.querySelectorAll(".recent .chip")];
    const [dot, still] = [run, other].map((x) => x.querySelector<HTMLElement>(".agdot")!);
    expect(dot.classList.contains("run")).toBe(true);
    expect(dot.getAttribute("role")).toBe("img");
    expect(dot.getAttribute("aria-label")).toBe("Replying");
    expect(run.children.length).toBe(2); // the dot and the title, nothing more
    expect(still.classList.contains("run")).toBe(false);
    expect(still.hasAttribute("role") || still.hasAttribute("aria-label")).toBe(false);
    expect(still.style.color).toBe(dot.style.color); // the agent's colour either way
    expect(still.style.color).not.toBe("");
  });
  it("scrolls sideways with a plain wheel and leaves a sideways one to the browser", () => {
    comp = mount(Recent, { target: document.body, props: { lang: "en", items: [c("a", "codex")], current: "", onopen() {}, safe: () => null } });
    const row = document.querySelector<HTMLElement>(".recent")!;
    const wheel = (deltaX: number, deltaY: number) => row.dispatchEvent(new WheelEvent("wheel", { deltaX, deltaY, bubbles: true }));
    wheel(0, 90);
    expect(row.scrollLeft).toBe(90);
    wheel(0, -40);
    expect(row.scrollLeft).toBe(50);
    wheel(60, 10);
    expect(row.scrollLeft).toBe(50);
  });
  it("counts lines and pages, leaves a zoom alone and moves a diagonal wheel once", () => {
    comp = mount(Recent, { target: document.body, props: { lang: "en", items: [c("a", "codex")], current: "", onopen() {}, safe: () => null } });
    const row = document.querySelector<HTMLElement>(".recent")!;
    Object.defineProperty(row, "clientWidth", { value: 300 });
    const wheel = (o: WheelEventInit) => { row.scrollLeft = 0; const e = new WheelEvent("wheel", { bubbles: true, cancelable: true, ...o }); row.dispatchEvent(e); return [row.scrollLeft, e.defaultPrevented]; };
    expect(wheel({ deltaY: 3, deltaMode: 1 })).toEqual([48, true]);
    expect(wheel({ deltaY: 1, deltaMode: 2 })).toEqual([300, true]);
    expect(wheel({ deltaY: 90, ctrlKey: true })).toEqual([0, false]); // zoom
    expect(wheel({ deltaX: 20, deltaY: 90 })).toEqual([90, true]); // ours: the browser's own sideways part is stopped
    expect(wheel({ deltaX: 90, deltaY: 20 })).toEqual([0, false]); // the browser's
  });
  it("renders nothing without chats", () => {
    comp = mount(Recent, { target: document.body, props: { lang: "en", items: [], current: "", onopen() {}, safe: () => null } });
    expect(document.querySelector(".recent")).toBeNull();
  });
});
