import { describe, it, expect, afterEach, vi } from "vitest";
import { mount, unmount, flushSync, tick } from "svelte";

vi.mock("$lib/api", () => ({ searchFiles: async () => [] }));
(globalThis as { ResizeObserver?: unknown }).ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} };
Element.prototype.scrollIntoView ??= function () {};
import Composer from "./Composer.svelte";
import { token } from "$lib/attachments";

let app: ReturnType<typeof mount> | null = null;
type Spies = { onsend: ReturnType<typeof vi.fn>; oncommand: ReturnType<typeof vi.fn>; onqueue: ReturnType<typeof vi.fn>; onsendnow: ReturnType<typeof vi.fn> };
const render = (props: Record<string, unknown> = {}): Spies => {
  const spies = { onsend: vi.fn(() => true), oncommand: vi.fn(), onqueue: vi.fn(() => true), onsendnow: vi.fn(() => true) };
  app = mount(Composer, {
    target: document.body,
    props: { lang: "en", agent: "claude", agentName: "Claude", folderLabel: "w", commands: [], onstop() {}, onfolder() {}, onerror() {}, onimage() {}, ...spies, ...props } as never,
  });
  flushSync();
  return spies;
};
afterEach(() => { if (app) unmount(app); app = null; document.body.innerHTML = ""; });

const ta = () => document.querySelector("textarea")!;
const type = async (v: string) => { ta().value = v; ta().setSelectionRange(v.length, v.length); ta().dispatchEvent(new Event("input", { bubbles: true })); flushSync(); await tick(); };
const press = async (key: string, opts: KeyboardEventInit = {}) => { ta().dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...opts })); flushSync(); await tick(); };

describe("composer / commands", () => {
  it("a dock command calls oncommand and sends nothing", async () => {
    const s = render();
    await type("/usage");
    await press("Escape"); // close the suggestions: Enter then submits the draft as typed
    await press("Enter");
    expect(s.oncommand).toHaveBeenCalledWith(expect.objectContaining({ name: "usage", tier: "dock" }));
    expect(s.onsend).not.toHaveBeenCalled();
    expect(ta().value).toBe("");
  });
  it("a terminal command calls oncommand", async () => {
    const s = render();
    await type("/config");
    await press("Escape");
    await press("Enter");
    expect(s.oncommand).toHaveBeenCalledWith(expect.objectContaining({ name: "config", tier: "terminal" }));
    expect(s.onsend).not.toHaveBeenCalled();
  });
  it("an agent command is sent", async () => {
    const s = render({ commands: [{ name: "compact", description: "c" }] });
    await type("/compact");
    await press("Escape");
    await press("Enter");
    expect(s.onsend).toHaveBeenCalledWith("/compact", []);
    expect(s.oncommand).not.toHaveBeenCalled();
  });
  it("an unknown token shows the bar and keeps the draft", async () => {
    const s = render();
    await type("/nope");
    await press("Escape");
    await press("Enter");
    expect(document.querySelector(".unknowncmd")).not.toBeNull();
    expect(s.onsend).not.toHaveBeenCalled();
    expect(ta().value).toBe("/nope");
    // Its buttons must not share a class with the composer's round Send button (`.send` sizes it 34 px).
    expect(document.querySelector(".unknowncmd .send")).toBeNull();
    (document.querySelector(".unknowncmd .uc-send") as HTMLButtonElement).click();
    flushSync();
    expect(s.onsend).toHaveBeenCalledWith("/nope", []);
    expect(document.querySelector(".unknowncmd")).toBeNull();
  });
  it("the unknown bar closes on Escape or on editing, the draft stays", async () => {
    render();
    await type("/nope");
    await press("Escape");
    await press("Enter");
    await press("Escape");
    expect(document.querySelector(".unknowncmd")).toBeNull();
    expect(ta().value).toBe("/nope");
    await press("Enter");
    expect(document.querySelector(".unknowncmd")).not.toBeNull();
    await type("/nope2");
    expect(document.querySelector(".unknowncmd")).toBeNull();
  });
  it("the unknown bar opens the terminal", async () => {
    const s = render();
    await type("/nope");
    await press("Escape");
    await press("Enter");
    (document.querySelector(".unknowncmd .uc-term") as HTMLButtonElement).click();
    flushSync();
    expect(s.oncommand).toHaveBeenCalledWith({ name: "nope", description: "", tier: "terminal" });
  });
  it("suggestion Enter goes through classify", async () => {
    const s = render();
    await type("/confi");
    await press("Enter");
    expect(s.oncommand).toHaveBeenCalledWith(expect.objectContaining({ name: "config", tier: "terminal" }));
    expect(s.onsend).not.toHaveBeenCalled();
    expect(ta().value).toBe("");
  });
  it("a picked agent command is inserted for its arguments", async () => {
    const s = render({ commands: [{ name: "compact", description: "c" }] });
    await type("/compa");
    await press("Enter");
    expect(ta().value).toBe("/compact ");
    expect(s.onsend).not.toHaveBeenCalled();
  });
  it("while running, dock commands run at once and agent commands queue", async () => {
    const s = render({ running: true, commands: [{ name: "compact", description: "c" }] });
    await type("/usage");
    await press("Escape");
    await press("Enter");
    expect(s.oncommand).toHaveBeenCalledWith(expect.objectContaining({ name: "usage" }));
    expect(s.onqueue).not.toHaveBeenCalled();
    await type("/compact");
    await press("Escape");
    await press("Enter");
    expect(s.onqueue).toHaveBeenCalledWith("/compact", []);
  });
  it("paths are sent as prose", async () => {
    const s = render();
    await type("/home/me/x.log fails");
    await press("Enter");
    expect(s.onsend).toHaveBeenCalledWith("/home/me/x.log fails", []);
  });
  it("a suggestion picked in the middle of a draft runs the command and keeps the rest", async () => {
    const s = render();
    await type("please fix /confi");
    await press("Enter");
    expect(s.oncommand).toHaveBeenCalledWith(expect.objectContaining({ name: "config", tier: "terminal" }));
    expect(s.onsend).not.toHaveBeenCalled();
    expect(ta().value).toBe("please fix ");
  });
  it("a dock command with an image in the draft is still the dock's, and the image stays", async () => {
    const s = render();
    const att = { id: "i1", path: "/d/a.png", url: "data:image/png;base64,AA" };
    (app as unknown as { setDraft: (t: string, a: unknown[]) => void }).setDraft("/usage " + token(1), [att]);
    flushSync();
    await press("Enter");
    expect(s.oncommand).toHaveBeenCalledWith(expect.objectContaining({ name: "usage", tier: "dock" }));
    expect(s.onsend).not.toHaveBeenCalled();
    expect(ta().value).toBe(token(1));
  });
  it("a new draft (another chat) closes the unknown bar", async () => {
    render();
    await type("/nope");
    await press("Escape");
    await press("Enter");
    expect(document.querySelector(".unknowncmd")).not.toBeNull();
    (app as unknown as { setDraft: (t: string, a: unknown[]) => void }).setDraft("other chat", []);
    flushSync();
    expect(document.querySelector(".unknowncmd")).toBeNull();
  });
  it("Send as message keeps the Ctrl+Enter intent (into the running answer)", async () => {
    const s = render({ running: true });
    await type("/nope");
    await press("Escape");
    await press("Enter", { ctrlKey: true });
    (document.querySelector(".unknowncmd .uc-send") as HTMLButtonElement).click();
    flushSync();
    expect(s.onsendnow).toHaveBeenCalledWith("/nope", []);
    expect(s.onqueue).not.toHaveBeenCalled();
  });
  it("markers", async () => {
    render({ commands: [{ name: "compact", description: "c" }] });
    await type("/");
    const mark = (n: string) => [...document.querySelectorAll(".aci")].find((r) => r.querySelector(".k")!.textContent === "/" + n)?.querySelector(".mk")?.textContent ?? null;
    expect(mark("usage")).toBe("Edgemate");
    expect(mark("config")).toBe("↗ Terminal");
    expect(mark("compact")).toBeNull();
  });
});
