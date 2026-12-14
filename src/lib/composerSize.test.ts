import { describe, it, expect } from "vitest";
import { composerHeight } from "./composerSize";

// line 20px, vertical padding 10px
describe("composerHeight", () => {
  it("never shrinks below two lines", () => {
    expect(composerHeight(30, 20, 10)).toEqual({ height: 50, scroll: false });
  });
  it("grows with the text up to five lines", () => {
    expect(composerHeight(90, 20, 10)).toEqual({ height: 90, scroll: false });
  });
  it("stops at five lines and scrolls beyond", () => {
    expect(composerHeight(110, 20, 10)).toEqual({ height: 110, scroll: false });
    expect(composerHeight(300, 20, 10)).toEqual({ height: 110, scroll: true });
  });
});
