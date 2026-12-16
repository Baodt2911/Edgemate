import { describe, it, expect, afterEach, vi } from "vitest";
import { mount, unmount, flushSync } from "svelte";
import Message from "./Message.svelte";

let app: ReturnType<typeof mount> | null = null;
const render = (props: Record<string, unknown>) => {
  app = mount(Message, { target: document.body, props: { lang: "en", text: "", ...props } as never });
  flushSync();
};
afterEach(() => { if (app) unmount(app); app = null; document.body.innerHTML = ""; });

describe("Message labels", () => {
  it("an answer names its agent with the icon and the model apart", () => {
    render({ role: "assistant", text: "hi", agentName: "Codex", agent: "codex", modelName: "GPT-6.1" });
    expect(document.querySelector(".who img.agico")).not.toBeNull();
    expect(document.querySelector(".who")!.textContent!.replace(/\s+/g, " ").trim()).toBe("Codex · GPT-6.1");
    expect(document.querySelector(".who .mdl")!.textContent).toContain("GPT-6.1");
  });
  it("an answer without a model shows only the agent", () => {
    render({ role: "assistant", text: "hi", agentName: "Claude", agent: "claude" });
    expect(document.querySelector(".who")!.textContent!.trim()).toBe("Claude");
    expect(document.querySelector(".who .mdl")).toBeNull();
  });
  it("a switch is a thin line, not a boxed notice", () => {
    render({ role: "notice", text: "switched:claude" });
    expect(document.querySelector(".switchline")!.textContent).toContain("Switched to Claude");
    expect(document.querySelector(".notice")).toBeNull();
  });
  it("a switch after an answer reads from → to, with both agents' icons", () => {
    render({ role: "notice", text: "switched:codex", from: "claude" });
    const line = document.querySelector(".switchline")!;
    expect(line.textContent!.replace(/\s+/g, " ").trim()).toBe("Claude → Codex");
    expect(line.querySelectorAll("img.agico").length).toBe(2);
    expect(line.querySelector(".to")!.textContent).toContain("Codex");
    expect(line.getAttribute("aria-label")).toBe("Switched to Codex");
  });
  it("a sent message is as wide as its text and copies it from a button", async () => {
    const write = vi.fn(async () => {});
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: write } });
    render({ role: "user", text: "tạo thử 1 file khác" });
    const row = document.querySelector(".merow")!;
    expect(row.querySelector(".msg.me")!.textContent).toContain("tạo thử 1 file khác");
    (row.querySelector(".mecopy") as HTMLButtonElement).click();
    await Promise.resolve();
    expect(write).toHaveBeenCalledWith("tạo thử 1 file khác");
  });
  it("other notices keep their box", () => {
    render({ role: "notice", text: "context_moved" });
    expect(document.querySelector(".notice")).not.toBeNull();
    expect(document.querySelector(".switchline")).toBeNull();
  });
});
