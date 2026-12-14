import { describe, it, expect } from "vitest";
import { createTurnTracker } from "./turns";

const deferred = () => {
  let resolve!: (n: number) => void;
  const p = new Promise<number>((r) => (resolve = r));
  return { p, resolve };
};

describe("turn tracker", () => {
  it("Stop before the send is acknowledged waits for that send's id", async () => {
    const t = createTurnTracker();
    const d = deferred();
    t.begin(d.p);
    const target = t.stopTarget();
    d.resolve(7);
    expect(await target).toBe(7);
  });
  it("a late acknowledgment of an older send never replaces the newer id", async () => {
    const t = createTurnTracker();
    const a = deferred(), b = deferred();
    t.begin(a.p);
    t.begin(b.p);
    b.resolve(2);
    await Promise.resolve();
    a.resolve(1);
    await new Promise((r) => setTimeout(r, 0));
    expect(await t.stopTarget()).toBe(2);
  });
  it("a failed send has nothing to stop", async () => {
    const t = createTurnTracker();
    t.begin(Promise.reject(new Error("busy")));
    expect(await t.stopTarget()).toBeNull();
  });
  it("reset forgets the old chat's turn", async () => {
    const t = createTurnTracker();
    t.begin(Promise.resolve(3));
    t.reset();
    expect(await t.stopTarget()).toBeNull();
  });
});
