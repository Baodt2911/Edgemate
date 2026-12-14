import { describe, it, expect } from "vitest";
import { createTurnTracker } from "./turns";

const deferred = () => {
  let resolve!: (n: number) => void;
  const p = new Promise<number>((r) => (resolve = r));
  return { p, resolve };
};
const tick = () => new Promise((r) => setTimeout(r, 0));

describe("turn tracker", () => {
  it("before the send is acknowledged, Stop has its request id at once", async () => {
    const t = createTurnTracker();
    const d = deferred();
    t.begin(d.p, 5);
    expect(t.target()).toEqual({ req: 5, id: null, settled: false });
    d.resolve(7);
    await tick();
    expect(t.target()).toEqual({ req: 5, id: 7, settled: true });
  });
  it("a late acknowledgment of an older send never replaces the newer id", async () => {
    const t = createTurnTracker();
    const a = deferred(), b = deferred();
    t.begin(a.p, 1);
    t.begin(b.p, 2);
    b.resolve(20);
    await tick();
    a.resolve(10);
    await tick();
    expect(t.target()).toEqual({ req: 2, id: 20, settled: true });
  });
  it("a failed send has nothing to stop", async () => {
    const t = createTurnTracker();
    t.begin(Promise.reject(new Error("busy")), 3);
    await tick();
    expect(t.target()).toEqual({ req: 3, id: null, settled: true });
  });
  it("reset forgets the old chat's turn", async () => {
    const t = createTurnTracker();
    t.begin(Promise.resolve(3), 4);
    t.reset();
    expect(t.target()).toEqual({ req: null, id: null, settled: true });
  });
  it("a Stop pressed before the acknowledgment is sent again to the turn it names", async () => {
    const stops: number[] = [];
    const t = createTurnTracker((id) => stops.push(id));
    const d = deferred();
    t.begin(d.p, 5);
    t.stopRequested();
    d.resolve(7);
    await tick();
    expect(stops).toEqual([7]);
  });
});
