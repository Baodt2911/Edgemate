import { describe, it, expect, afterEach, vi } from "vitest";
import { mount, unmount, flushSync } from "svelte";
import ApprovalCard from "./ApprovalCard.svelte";

let app: ReturnType<typeof mount> | null = null;
const render = (props: Record<string, unknown>) => {
  const onanswer = vi.fn();
  app = mount(ApprovalCard, { target: document.body, props: { lang: "en", agentName: "Claude", kind: "command", title: "rm -rf build", always: false, once: true, busy: false, onanswer, ...props } as never });
  flushSync();
  return onanswer;
};
afterEach(() => { if (app) unmount(app); app = null; document.body.innerHTML = ""; });
const btn = (c: string) => document.querySelector(`.ap-card .${c}`) as HTMLButtonElement | null;

describe("approval card", () => {
  it("says what the agent wants, like a tool row", () => {
    render({ kind: "file_edit", title: "D:/w/src/a.rs" });
    const t = document.querySelector(".ap-card")!.textContent!.replace(/\s+/g, " ");
    expect(t).toContain("Claude wants to:");
    expect(t).toContain("Edited");
    expect(t).toContain("a.rs");
  });
  it("shows the whole request on press (a long command, every path)", () => {
    render({ title: "npm run build && npm run test -- --watch=false --reporter=dot" });
    expect(document.querySelector(".ap-card .ap-full")).toBeNull();
    (document.querySelector(".ap-card .ap-what") as HTMLButtonElement).click();
    flushSync();
    expect(document.querySelector(".ap-card .ap-full")!.textContent).toBe("npm run build && npm run test -- --watch=false --reporter=dot");
  });
  it("offers Always allow only when the CLI can", () => {
    render({});
    expect(btn("ap-always")).toBeNull();
    unmount(app!); app = null;
    render({ always: true });
    expect(btn("ap-always")).not.toBeNull();
  });
  it("offers only Always when the agent cannot allow just once", () => {
    render({ always: true, once: false });
    expect(btn("ap-once")).toBeNull();
    expect(btn("ap-always")).not.toBeNull();
  });
  it("answers once and is disabled while the answer travels", () => {
    const on = render({ always: true });
    btn("ap-deny")!.click();
    expect(on).toHaveBeenCalledWith("deny");
    unmount(app!); app = null;
    render({ busy: true });
    expect(btn("ap-once")!.disabled).toBe(true);
    expect(btn("ap-deny")!.disabled).toBe(true);
  });
});
