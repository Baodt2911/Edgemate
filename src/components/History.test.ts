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
  it("asks for more rows when the filter leaves too few to scroll", () => {
    const onmore = vi.fn();
    comp = mount(History, { target: document.body, props: props([c("a", "codex")], { onmore, hasMore: true }) });
    document.querySelectorAll<HTMLButtonElement>(".hist .filters button")[1].click(); flushSync();
    expect(onmore).toHaveBeenCalled();
  });
});

describe("Recent row", () => {
  it("shows the four newest chats, marks the open one and opens on click", () => {
    const onopen = vi.fn();
    const items = ["a", "b", "c", "d", "e"].map((id, i) => c(id, "codex", i * 1000));
    comp = mount(Recent, { target: document.body, props: { lang: "en", items, current: "b", onopen } });
    const chips = [...document.querySelectorAll<HTMLButtonElement>(".recent .chip")];
    expect(chips.map((x) => x.textContent?.trim())).toEqual(["chat a", "chat b", "chat c", "chat d"]);
    expect(chips[1].getAttribute("aria-current")).toBe("true");
    chips[2].click();
    expect(onopen).toHaveBeenCalledWith("c");
  });
  it("renders nothing without chats", () => {
    comp = mount(Recent, { target: document.body, props: { lang: "en", items: [], current: "", onopen() {} } });
    expect(document.querySelector(".recent")).toBeNull();
  });
});
