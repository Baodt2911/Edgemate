import { describe, it, expect, afterEach, vi } from "vitest";
import { mount, unmount, flushSync } from "svelte";
import Message from "./Message.svelte";
import { openLocalFile } from "#lib/api";

vi.mock("#lib/api", () => ({ openLocalFile: vi.fn() }));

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

describe("local file links", () => {
  const link = "[Open report](C:/Work/report.html)";
  it("rendering a link opens nothing; pressing Open file asks Rust with the chat's folder", async () => {
    vi.mocked(openLocalFile).mockClear();
    vi.mocked(openLocalFile).mockResolvedValue(undefined);
    render({ role: "assistant", text: link, folder: "C:\\Work", convId: "chat-1" });
    expect(openLocalFile).not.toHaveBeenCalled();
    document.querySelector<HTMLButtonElement>(".flink")!.click();
    expect(openLocalFile).toHaveBeenCalledWith("chat-1", "C:\\Work\\report.html");
  });
  it("a refusal is shown after the link and its copy icon stays, with no second Copy path", async () => {
    vi.mocked(openLocalFile).mockRejectedValue("unsupported_type");
    render({ role: "assistant", text: link, folder: "C:\\Other" });
    document.querySelector<HTMLButtonElement>(".flink")!.click();
    await vi.waitFor(() => expect(document.querySelector(".ferr")?.textContent).toContain("This file type cannot be opened"));
    expect(document.querySelector(".ferr .fcopy")).toBeNull(); // no second Copy path
    expect(document.querySelector(".fileref.haserr .fcopy")).not.toBeNull();
  });
  it("a Codex citation opens nothing on render; Rust alone refuses a cited .docx, and its copy icon stays", async () => {
    vi.mocked(openLocalFile).mockClear();
    vi.mocked(openLocalFile).mockRejectedValue("unsupported_type");
    render({ role: "assistant", text: 'Report\n\n:codex-file-citation{path="C:/Work/Báo cáo.docx" purpose="output"}', convId: "chat-1" });
    expect(openLocalFile).not.toHaveBeenCalled();
    const b = document.querySelector<HTMLButtonElement>(".flink")!;
    expect(b.textContent).toBe("Báo cáo.docx");
    b.click();
    expect(openLocalFile).toHaveBeenCalledWith("chat-1", "C:\\Work\\Báo cáo.docx");
    await vi.waitFor(() => expect(document.querySelector(".ferr")?.textContent).toContain("This file type cannot be opened"));
    expect(document.querySelector(".fileref.haserr .fcopy")).not.toBeNull();
  });
  it("Copy path copies the resolved path", async () => {
    const write = vi.fn(async () => {});
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: write } });
    render({ role: "assistant", text: link });
    document.querySelector<HTMLButtonElement>(".fcopy")!.click();
    await vi.waitFor(() => expect(write).toHaveBeenCalledWith("C:\\Work\\report.html"));
  });
  it("copying after a refusal keeps the refusal and the visible icon", async () => {
    vi.mocked(openLocalFile).mockRejectedValue("not_found");
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: vi.fn(async () => {}) } });
    render({ role: "assistant", text: link, convId: "chat-1" });
    document.querySelector<HTMLButtonElement>(".flink")!.click();
    await vi.waitFor(() => expect(document.querySelector(".ferr")).not.toBeNull());
    document.querySelector<HTMLButtonElement>(".fileref .fcopy")!.click();
    await vi.waitFor(() => expect(document.querySelector(".fileref .fcopy")!.classList.contains("done")).toBe(true));
    expect(document.querySelector(".ferr")).not.toBeNull();
    expect(document.querySelector(".fileref.haserr")).not.toBeNull();
  });
  it("a failed copy shows as a failure, and only the latest press is shown", async () => {
    let first!: (v?: unknown) => void;
    const write = vi.fn().mockImplementationOnce(() => new Promise((r) => (first = r))).mockImplementationOnce(async () => { throw new Error("denied"); });
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: write } });
    render({ role: "assistant", text: link });
    const icon = document.querySelector<HTMLButtonElement>(".fileref .fcopy")!;
    icon.click();
    icon.click();
    await vi.waitFor(() => expect(icon.classList.contains("fail")).toBe(true));
    first();
    await new Promise((r) => setTimeout(r, 0));
    expect(icon.classList.contains("done")).toBe(false); // the older press settled last and is ignored
    expect(icon.getAttribute("aria-label")).toBe("Copy failed");
  });
  it("a double click opens once", async () => {
    vi.mocked(openLocalFile).mockClear();
    vi.mocked(openLocalFile).mockResolvedValue(undefined);
    render({ role: "assistant", text: link, convId: "chat-1" });
    const b = document.querySelector<HTMLButtonElement>(".flink")!;
    b.click();
    b.click();
    b.click();
    await Promise.resolve();
    expect(openLocalFile).toHaveBeenCalledTimes(1);
  });
  it("a held Enter (repeating keydown) is cancelled", () => {
    render({ role: "assistant", text: link, convId: "chat-1" });
    const b = document.querySelector<HTMLButtonElement>(".flink")!;
    const held = new KeyboardEvent("keydown", { key: "Enter", repeat: true, bubbles: true, cancelable: true });
    b.dispatchEvent(held);
    expect(held.defaultPrevented).toBe(true);
    const first = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
    b.dispatchEvent(first);
    expect(first.defaultPrevented).toBe(false);
  });
});
