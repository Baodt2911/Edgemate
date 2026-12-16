import { describe, expect, it } from "vitest";
import { browse, type Browse } from "./inputHistory";

const sent = ["first", "second", "third"];
const start: Browse = { at: -1, draft: "" };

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
    expect(b).toEqual({ state: start, text: "half typed" }); // the draft as it was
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
