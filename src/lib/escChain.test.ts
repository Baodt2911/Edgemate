import { describe, it, expect, vi } from "vitest";
import { handleEscape } from "./escChain";

const layer = (on: boolean) => ({ open: () => on, close: vi.fn() });

describe("escChain", () => {
  it("closes_only_the_first_open_layer", () => {
    const a = layer(false), b = layer(true), c = layer(true);
    expect(handleEscape([a, b, c])).toBe(true);
    expect(a.close).not.toHaveBeenCalled();
    expect(b.close).toHaveBeenCalledTimes(1);
    expect(c.close).not.toHaveBeenCalled();
  });
  it("returns_false_when_nothing_is_open", () => {
    const a = layer(false), b = layer(false);
    expect(handleEscape([a, b])).toBe(false);
    expect(a.close).not.toHaveBeenCalled();
    expect(b.close).not.toHaveBeenCalled();
  });
});
