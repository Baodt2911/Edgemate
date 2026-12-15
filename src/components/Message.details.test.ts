import { describe, it, expect, afterEach } from "vitest";
import { mount, unmount, flushSync } from "svelte";
import Message from "./Message.svelte";

let app: ReturnType<typeof mount> | null = null;
const render = (props: Record<string, unknown>) => {
  app = mount(Message, { target: document.body, props: { lang: "en", text: "", role: "assistant", agentName: "Codex", ...props } as never });
  flushSync();
};
afterEach(() => { if (app) unmount(app); app = null; document.body.innerHTML = ""; });

const tools = [
  { id: "a", kind: "command", title: "npm test", output: "ok\n3 passed", exitCode: 0, ok: true },
  { id: "b", kind: "other", title: "Skill: superpowers:brainstorming", ok: true, output: "" },
  { id: "c", kind: "file_edit", title: "src/a.rs" },
];
const click = (el: Element | null) => { (el as HTMLElement).click(); flushSync(); };

describe("tool details", () => {
  it("are collapsed until the summary is pressed", () => {
    render({ text: "done", tools, activity: { commands: 1, files: 1, others: 1 } });
    const btn = document.querySelector("button.act")!;
    expect(btn.getAttribute("aria-expanded")).toBe("false");
    expect(document.querySelector(".calls")).toBeNull();
    click(btn);
    expect(btn.getAttribute("aria-expanded")).toBe("true");
    const rows = [...document.querySelectorAll(".calls .call")].map((r) => r.querySelector(".ct")!.textContent);
    expect(rows).toEqual(["npm test", "Skill: superpowers:brainstorming", "src/a.rs"]);
    click(btn);
    expect(document.querySelector(".calls")).toBeNull();
  });
  it("show a call's output only when that call is pressed", () => {
    render({ text: "done", tools, activity: { commands: 1, files: 1, others: 1 } });
    click(document.querySelector("button.act"));
    expect(document.querySelector(".calls pre")).toBeNull();
    click(document.querySelector(".calls .call button.ch"));
    expect(document.querySelector(".calls pre")!.textContent).toBe("ok\n3 passed");
  });
  it("mark a failed call with its exit code", () => {
    render({ text: "x", tools: [{ id: "a", kind: "command", title: "false", output: "", exitCode: 1, ok: false }], activity: { commands: 1, files: 0, others: 0 } });
    click(document.querySelector("button.act"));
    expect(document.querySelector(".call.bad")).not.toBeNull();
    expect(document.querySelector(".call .cs")!.textContent).toContain("1");
  });
  it("keep the focus on the summary when it folds the list around the focused call", () => {
    render({ text: "done", tools, activity: { commands: 1, files: 1, others: 1 } });
    const btn = document.querySelector("button.act") as HTMLButtonElement;
    click(btn);
    (document.querySelector(".calls .call button.ch") as HTMLButtonElement).focus();
    expect(document.activeElement?.closest(".calls")).not.toBeNull();
    click(btn);
    expect(document.querySelector(".calls")).toBeNull();
    expect(document.activeElement).toBe(btn);
  });
  it("let a call with several paths and no output show its whole title", () => {
    render({ text: "x", tools: [{ id: "a", kind: "file_edit", title: "a.rs\nb.rs\nc.rs\nd.rs", ok: true }], activity: { commands: 0, files: 1, others: 0 } });
    click(document.querySelector("button.act"));
    const ch = document.querySelector(".calls .call button.ch") as HTMLButtonElement;
    expect(ch.disabled).toBe(false);
    expect(document.querySelector(".call .ct.full")).toBeNull();
    click(ch);
    expect(document.querySelector(".call .ct.full")).not.toBeNull();
  });
  it("show no summary button when nothing was used", () => {
    render({ text: "hi", tools: [], activity: { commands: 0, files: 0, others: 0 } });
    expect(document.querySelector("button.act")).toBeNull();
  });
});

describe("turn status", () => {
  it("counts while the answer runs and says what the agent does", () => {
    render({ running: true, startedAt: 1000, now: 8200, thinking: true, tools: [], text: "" });
    expect(document.querySelector(".turn")!.textContent).toContain("Working for 7s");
    expect(document.querySelector(".live")!.textContent).toContain("Thinking");
    expect(document.querySelector(".live .pulse")).not.toBeNull();
  });
  it("names the tool being used", () => {
    render({ running: true, startedAt: 0, now: 2000, tools: [{ id: "a", kind: "other", title: "Skill: x" }], text: "" });
    expect(document.querySelector(".live")!.textContent).toContain("Using Skill: x");
    render({ running: true, startedAt: 0, now: 2000, tools: [{ id: "a", kind: "command", title: "npm test" }], text: "" });
    expect(document.querySelectorAll(".live")[1].textContent).toContain("Running npm test");
  });
  it("says Working when nothing more is known", () => {
    render({ running: true, startedAt: 0, now: 1000, tools: [], text: "" });
    expect(document.querySelector(".live")!.textContent).toContain("Working…");
  });
  it("shows how long a finished answer took, and no animation", () => {
    render({ running: false, elapsedMs: 12_000, status: "done", text: "hi", tools: [] });
    expect(document.querySelector(".turn")!.textContent).toContain("Worked for 12s");
    expect(document.querySelector(".live")).toBeNull();
    expect(document.querySelector(".pulse")).toBeNull();
  });
});
