import { describe, it, expect } from "vitest";
import { widthFromDrag } from "./dockWidth";

const B = { min_width: 320, max_width: 960 };

describe("widthFromDrag", () => {
  it("dragging_left_widens", () => {
    expect(widthFromDrag(420, 1500, 1460, B)).toBe(460);
    expect(widthFromDrag(420, 1500, 1540, B)).toBe(380);
    expect(widthFromDrag(420, 1500, 1500, B)).toBe(420);
  });
  it("clamped_to_bounds", () => {
    expect(widthFromDrag(420, 1500, 0, B)).toBe(960);
    expect(widthFromDrag(420, 1500, 1900, B)).toBe(320);
  });
  it("rounds_to_integer", () => {
    expect(widthFromDrag(420, 1500.4, 1460, B)).toBe(460);
    expect(widthFromDrag(420, 1500, 1459.5, B)).toBe(461);
    expect(Number.isInteger(widthFromDrag(420, 1500.3, 1458.9, B))).toBe(true);
  });
});
