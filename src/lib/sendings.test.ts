import { describe, expect, it } from "vitest";
import { createSendings } from "./sendings";
import type { Msg } from "./chatStore";

const msg = (text: string): Msg => ({ role: "user", text, tools: [], images: ["data:big"] });
const later = () => new Promise((r) => setTimeout(r, 5));

describe("messages on their way into an answer", () => {
  it("a taken message is let go at once when no chat is being read", () => {
    const s = createSendings();
    const e = s.add("a", msg("x"), 0);
    expect(s.of("a")).toEqual([e]);
    s.took(e);
    expect(s.of("a")).toEqual([]);
  });
  it("a taken message stays until the reads that may lack it are shown, then goes", async () => {
    const s = createSendings();
    const e = s.add("a", msg("x"), 0);
    let give!: (v: string) => void;
    const read = s.read(() => new Promise<string>((r) => (give = r)));
    give("old snapshot");
    expect(await read).toBe("old snapshot");
    s.took(e); // between the read and showing it
    expect(s.of("a")).toEqual([e]);
    await later();
    expect(s.of("a")).toEqual([]);
  });
  it("deleting a chat, or all, lets its messages go and a late refusal does nothing", () => {
    const s = createSendings();
    const [a, b, c] = ["a", "b", "c"].map((id) => s.add(id, msg(id), 0));
    s.deleted("a");
    expect([s.of("a"), s.of("b")]).toEqual([[], [b]]);
    expect([s.refused(a), s.refused(b)]).toEqual([false, true]);
    s.deleted("*");
    expect(s.of("c")).toEqual([]);
    expect(s.refused(c)).toBe(false);
  });
  it("parking marks only the messages of that chat", () => {
    const s = createSendings();
    const [a, b] = ["a", "b"].map((id) => s.add(id, msg(id), 0));
    s.park("a");
    expect([a.parked, b.parked]).toEqual([true, false]);
  });
});
