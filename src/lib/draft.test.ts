import { describe, it, expect, vi } from "vitest";
import { submitDraft, createSerial } from "./draft";
import { token, type Att } from "./attachments";

const att = (id: string): Att => ({ id, path: "/a/" + id, url: "u" + id });

describe("submitDraft", () => {
  it("a refused send keeps the untrimmed text and every image", () => {
    const atts = [att("a")];
    const r = submitDraft("  look " + token(1) + "  ", atts, () => false);
    expect(r).toEqual({ text: "  look " + token(1) + "  ", atts });
  });
  it("an accepted send clears the composer", () => {
    expect(submitDraft("hi", [], () => true)).toEqual({ text: "", atts: [] });
  });
  it("tokens are synced before sending: a deleted token drops its image", () => {
    const send = vi.fn(() => true);
    submitDraft("only text", [att("a")], send);
    expect(send).toHaveBeenCalledWith("only text", []);
  });
  it("the agent gets plain [Image #n] tokens", () => {
    const send = vi.fn(() => true);
    submitDraft("see " + token(1), [att("a")], send);
    expect(send).toHaveBeenCalledWith("see [Image #1]", [att("a")]);
  });
  it("nothing to send leaves everything as it is", () => {
    const send = vi.fn(() => true);
    expect(submitDraft("   ", [], send)).toEqual({ text: "   ", atts: [] });
    expect(send).not.toHaveBeenCalled();
  });
});

describe("createSerial", () => {
  it("runs jobs one after another even when an earlier one is slower", async () => {
    const run = createSerial();
    const order: string[] = [];
    const slow = run(async () => { await new Promise((r) => setTimeout(r, 30)); order.push("first"); });
    const fast = run(async () => { order.push("second"); });
    await Promise.all([slow, fast]);
    expect(order).toEqual(["first", "second"]);
  });
  it("counts pending jobs", async () => {
    const run = createSerial();
    const p = run(() => new Promise((r) => setTimeout(r, 10)));
    expect(run.pending()).toBe(1);
    await p;
    expect(run.pending()).toBe(0);
  });
});
