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
  it("names a running chat in words, in place of its time, apart from an unread one", () => {
    const items = [{ ...c("a", "codex"), running: true, unread: true }, { ...c("b", "claude"), unread: true }, c("d", "agy")];
    comp = mount(History, { target: document.body, props: props(items) });
    const [run, unread, plain] = [...document.querySelectorAll<HTMLElement>(".hist .open")];
    expect(run.querySelector(".runtext")?.textContent).toBe("Replying");
    expect(run.querySelector(".dot.run")?.getAttribute("aria-hidden")).toBe("true"); // the word is its name
    expect(run.querySelector(".time, .dot.unread")).toBeNull();
    expect(unread.querySelector(".dot.unread")?.getAttribute("role")).toBe("img");
    expect(unread.querySelector(".dot.unread")?.getAttribute("aria-label")).toBe("New reply");
    for (const row of [unread, plain]) {
      expect(row.querySelector(".dot.run, .runtext")).toBeNull();
      expect(row.querySelector(".time")).not.toBeNull();
    }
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
    comp = mount(Recent, { target: document.body, props: { lang: "en", items, current: "b", onopen } });
    const chips = [...document.querySelectorAll<HTMLButtonElement>(".recent .chip")];
    expect(chips.map((x) => x.textContent?.trim())).toEqual([..."abcdefgh"].map((id) => "chat " + id));
    expect(chips[1].getAttribute("aria-current")).toBe("true");
    chips[2].click();
    expect(onopen).toHaveBeenCalledWith("c");
  });
  it("marks only the running chats, on the agent's own dot, with a name", () => {
    comp = mount(Recent, { target: document.body, props: { lang: "en", items: [{ ...c("a", "codex"), running: true }, { ...c("b", "codex"), unread: true }], current: "", onopen() {} } });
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
    comp = mount(Recent, { target: document.body, props: { lang: "en", items: [c("a", "codex")], current: "", onopen() {} } });
    const row = document.querySelector<HTMLElement>(".recent")!;
    const wheel = (deltaX: number, deltaY: number) => row.dispatchEvent(new WheelEvent("wheel", { deltaX, deltaY, bubbles: true }));
    wheel(0, 90);
    expect(row.scrollLeft).toBe(90);
    wheel(0, -40);
    expect(row.scrollLeft).toBe(50);
    wheel(60, 10);
    expect(row.scrollLeft).toBe(50);
  });
  it("renders nothing without chats", () => {
    comp = mount(Recent, { target: document.body, props: { lang: "en", items: [], current: "", onopen() {} } });
    expect(document.querySelector(".recent")).toBeNull();
  });
});
