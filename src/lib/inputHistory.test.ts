import { describe, expect, it } from "vitest";
import { browse, type Browse } from "./inputHistory";

const sent = ["first", "second", "third"];
const start: Browse = { at: -1, draft: "", list: [], shown: "" };

describe("input history (Up/Down like the agents' CLIs)", () => {
  it("Up walks back from the newest, Down walks forward and gives the draft back", () => {
    let b = browse(start, "up", sent, "half typed")!;
    expect(b.text).toBe("third");
    b = browse(b.state, "up", sent, b.text)!;
    expect(b.text).toBe("second");
    b = browse(b.state, "up", sent, b.text)!;
    expect(b.text).toBe("first");
    expect(browse(b.state, "up", sent, b.text)).toBeNull(); // nothing older
    b = browse(b.state, "down", sent, b.text)!;
    b = browse(b.state, "down", sent, b.text)!;
    expect(b.text).toBe("third");
    b = browse(b.state, "down", sent, b.text)!;
    expect(b.text).toBe("half typed"); // the draft as it was
    expect(b.state.at).toBe(-1);
    expect(browse(b.state, "down", sent, b.text)).toBeNull();
  });
  it("nothing sent yet: nothing to recall", () => {
    expect(browse(start, "up", [], "")).toBeNull();
  });
  it("the same message twice in a row is recalled once", () => {
    const b = browse(start, "up", ["a", "b", "b"], "")!;
    expect(b.text).toBe("b");
    expect(browse(b.state, "up", ["a", "b", "b"], b.text)!.text).toBe("a");
  });
});

describe("input history keeps its own list while browsing", () => {
  it("a message sent meanwhile does not shift or repeat what is being browsed", () => {
    let b = browse(start, "up", ["a", "b"], "")!;
    expect(b.text).toBe("b");
    b = browse(b.state, "up", ["a", "b", "c"], b.text)!; // "c" arrived (a queued message went)
    expect(b.text).toBe("a");
  });
  it("a list that shrank (another chat) never yields undefined", () => {
    const b = browse(start, "up", ["a", "b", "c"], "")!;
    const r = browse({ ...b.state, at: 5 }, "down", [], b.text);
    expect(r === null || typeof r.text === "string").toBe(true);
  });
});
