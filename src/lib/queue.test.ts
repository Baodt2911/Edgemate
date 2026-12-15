import { describe, expect, it } from "vitest";
import { MAX_QUEUED, emptyQueue, enqueue, firstReady, pause, preview, remove, resume, take } from "./queue";

const att = (id: string) => ({ id, path: "/a/" + id + ".png", url: "data:" + id });

describe("message queue", () => {
  it("keeps messages in order and takes them by id", () => {
    let q = emptyQueue();
    q = enqueue(q, "a", "first", [])!;
    q = enqueue(q, "b", "second", [att("x")])!;
    expect(q.items.map((i) => i.raw)).toEqual(["first", "second"]);
    const t = take(q, "b");
    expect(t.item?.atts.map((a) => a.id)).toEqual(["x"]);
    expect(t.queue.items.map((i) => i.id)).toEqual(["a"]);
    expect(take(q, "nope").item).toBeNull();
  });
  it("refuses more than the limit and empty messages", () => {
    let q = emptyQueue();
    for (let i = 0; i < MAX_QUEUED; i++) q = enqueue(q, "id" + i, "m" + i, [])!;
    expect(enqueue(q, "over", "x", [])).toBeNull();
    expect(enqueue(emptyQueue(), "e", "   ", [])).toBeNull();
    expect(enqueue(emptyQueue(), "img", "", [att("x")])).not.toBeNull();
  });
  it("is ready to send its first message only when not paused", () => {
    let q = enqueue(emptyQueue(), "a", "first", [])!;
    expect(firstReady(q)?.id).toBe("a");
    q = pause(q);
    expect(firstReady(q)).toBeNull();
    expect(firstReady(resume(q))?.id).toBe("a");
    expect(firstReady(emptyQueue())).toBeNull();
  });
  it("forgets the pause once it is empty", () => {
    const q = pause(enqueue(emptyQueue(), "a", "x", [])!);
    expect(remove(q, "a").paused).toBe(false);
  });
  it("shows a one-line preview with the image count", () => {
    expect(preview({ id: "a", raw: "line one\nline two", atts: [] })).toBe("line one");
    expect(preview({ id: "a", raw: "", atts: [att("x"), att("y")] })).toBe("");
  });
});
