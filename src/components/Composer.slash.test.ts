import { describe, it, expect, afterEach, vi } from "vitest";
import { mount, unmount, flushSync, tick } from "svelte";

vi.mock("#lib/api", () => ({ searchFiles: async () => [], importDrop: () => new Promise(() => {}) }));
(globalThis as { ResizeObserver?: unknown }).ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} };
Element.prototype.scrollIntoView ??= function () {};
import Composer from "./Composer.svelte";
import { token } from "#lib/attachments";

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
  it("Codex's compact is described by Edgemate and sent to the chat", async () => {
    const s = render({ agent: "codex", agentName: "Codex", commands: [{ name: "compact", description: "" }] });
    await type("/compa");
    const row = [...document.querySelectorAll(".k")].find((k) => k.textContent === "/compact")?.parentElement;
    expect(row?.textContent).toContain("Compact the chat's context");
    expect(row?.textContent).not.toContain("Terminal");
    await type("/compact");
    await press("Escape");
    await press("Enter");
    expect(s.onsend).toHaveBeenCalledWith("/compact", []);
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
  it("a draft changed by a drop closes the unknown bar (no stale Send as message)", async () => {
    const s = render();
    await type("/nope");
    await press("Escape");
    await press("Enter");
    (app as unknown as { dropStarted: (id: number, n: number) => void }).dropStarted(1, 1);
    flushSync();
    await tick();
    expect(document.querySelector(".unknowncmd")).toBeNull();
    expect(s.onsend).not.toHaveBeenCalled();
  });
  it("Escape on a focused bar button closes the bar, keeps the draft and goes no further", async () => {
    render();
    await type("/nope");
    await press("Escape");
    await press("Enter");
    const outside = vi.fn();
    window.addEventListener("keydown", outside);
    const b = document.querySelector(".unknowncmd .uc-term") as HTMLButtonElement;
    b.focus();
    b.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    flushSync();
    window.removeEventListener("keydown", outside);
    expect(document.querySelector(".unknowncmd")).toBeNull();
    expect(document.activeElement).toBe(ta());
    expect(outside).not.toHaveBeenCalled();
    expect(ta().value).toBe("/nope");
  });
  it("a new draft with a bar button focused moves focus to the editor before the bar goes", async () => {
    render();
    await type("/nope");
    await press("Escape");
    await press("Enter");
    (document.querySelector(".unknowncmd .uc-send") as HTMLButtonElement).focus();
    const barThere: boolean[] = [];
    const focus = HTMLTextAreaElement.prototype.focus;
    HTMLTextAreaElement.prototype.focus = function (this: HTMLTextAreaElement, o?: FocusOptions) { barThere.push(document.querySelector(".unknowncmd") !== null); return focus.call(this, o); };
    try {
      (app as unknown as { setDraft: (t: string, a: unknown[]) => void }).setDraft("other chat", []);
      flushSync();
    } finally {
      HTMLTextAreaElement.prototype.focus = focus;
    }
    expect(barThere[0]).toBe(true);
  });
  it("Ctrl+Enter on a suggestion sends the draft (it never inserts)", async () => {
    const s = render({ commands: [{ name: "compact", description: "c" }] });
    await type("/compact");
    await press("Enter", { ctrlKey: true });
    expect(s.onsend).toHaveBeenCalledWith("/compact", []);
  });
  it("many agent commands never push Edgemate's or the terminal ones out of the list", async () => {
    render({ commands: Array.from({ length: 80 }, (_, i) => ({ name: "c" + i, description: "" })) });
    await type("/c");
    const names = [...document.querySelectorAll(".aci .k")].map((e) => e.textContent);
    expect(names).toEqual(expect.arrayContaining(["/clear", "/context", "/config"]));
    expect(names.indexOf("/clear")).toBeLessThan(names.indexOf("/c0"));
    expect(names.indexOf("/config")).toBeGreaterThan(names.indexOf("/c0"));
  });
  it("a very long unknown token is shortened in the bar", async () => {
    render();
    await type("/" + "x".repeat(200));
    await press("Escape");
    await press("Enter");
    expect(document.querySelector(".unknowncmd .ut")!.textContent!.length).toBeLessThan(120);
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

describe("composer / earlier messages with Up and Down", () => {
  const caretTo = (n: number) => { ta().setSelectionRange(n, n); };
  it("Up on an empty editor brings back the last message, then older ones; Down gives the draft back", async () => {
    render({ sent: ["first", "second"] });
    await press("ArrowUp");
    expect(ta().value).toBe("second");
    caretTo(0);
    await press("ArrowUp");
    expect(ta().value).toBe("first");
    caretTo(ta().value.length);
    await press("ArrowDown");
    expect(ta().value).toBe("second");
    caretTo(ta().value.length);
    await press("ArrowDown");
    expect(ta().value).toBe("");
  });
  it("a draft being typed comes back after browsing", async () => {
    render({ sent: ["old"] });
    await type("half");
    caretTo(0);
    await press("ArrowUp");
    expect(ta().value).toBe("old");
    caretTo(3);
    await press("ArrowDown");
    expect(ta().value).toBe("half");
  });
  it("Up inside a multi-line draft moves the caret, not the history", async () => {
    render({ sent: ["old"] });
    await type("line one\nline two");
    caretTo(12); // on the second line
    await press("ArrowUp");
    expect(ta().value).toBe("line one\nline two");
  });
  it("Up recalls only from an empty editor, the start of the text, or while browsing (never inside a soft-wrapped line)", async () => {
    render({ sent: ["old"] });
    await type("a long single line that the editor wraps on screen");
    caretTo(30);
    await press("ArrowUp");
    expect(ta().value).toBe("a long single line that the editor wraps on screen");
    await press("ArrowDown");
    expect(ta().value).toBe("a long single line that the editor wraps on screen");
  });
  it("a suggestion trigger with no matches still keeps Up away from the history", async () => {
    render({ sent: ["old"] });
    await type("/zzzz");
    await press("ArrowUp");
    expect(ta().value).toBe("/zzzz");
  });
  it("a new draft (another chat) ends browsing: Down never brings the other chat's draft", async () => {
    render({ sent: ["old"] });
    await type("mine");
    caretTo(0);
    await press("ArrowUp");
    (app as unknown as { setDraft: (t: string, a: unknown[]) => void }).setDraft("", []);
    flushSync();
    await press("ArrowDown");
    expect(ta().value).toBe("");
  });
  it("while browsing, the draft kept for the chat is the user's own, not the recalled text", async () => {
    render({ sent: ["old"] });
    await type("mine");
    caretTo(0);
    await press("ArrowUp");
    expect(ta().value).toBe("old");
    expect((app as unknown as { draft: () => { text: string } }).draft().text).toBe("mine");
  });
  it("a refused send of a recalled message keeps the way back to the draft", async () => {
    const s = render({ sent: ["old"] });
    s.onsend.mockReturnValue(false);
    await type("mine");
    caretTo(0);
    await press("ArrowUp");
    await press("Enter");
    expect(ta().value).toBe("old");
    caretTo(3);
    await press("ArrowDown");
    expect(ta().value).toBe("mine");
  });
  it("Up in an open suggestion list moves in the list", async () => {
    render({ sent: ["old"] });
    await type("/");
    await press("ArrowUp");
    expect(ta().value).toBe("/");
  });
});
