import { describe, it, expect, vi } from "vitest";
import { createGlass, dockClass, overlayAlpha, overlayAlphaFor } from "./glass";

const later = <T>(v: T, ms: number) => new Promise<T>((r) => setTimeout(() => r(v), ms));

describe("createGlass", () => {
  it("a failed refresh while shown falls back to solid", async () => {
    let bg: string | null = null;
    const results = ["data:a", null];
    const g = createGlass(async () => results.shift() ?? null, (v) => (bg = v), async () => true);
    await g.wallpaperChanged();
    expect(bg).toBe("data:a");
    await g.wallpaperChanged();
    expect(bg).toBeNull();
  });
  it("a slower, older result never replaces a newer one", async () => {
    let bg: string | null = "data:old";
    const calls = [later("data:stale", 30), later(null, 1)];
    const g = createGlass(() => calls.shift()!, (v) => (bg = v), async () => true);
    const first = g.refresh();
    const second = g.refresh();
    await Promise.all([first, second]);
    expect(bg).toBeNull();
  });
  it("a wallpaper change while hidden waits for the next show", async () => {
    const fetchBg = vi.fn(async () => "data:x");
    let bg: string | null = "data:old";
    const g = createGlass(fetchBg, (v) => (bg = v), async () => false);
    await g.wallpaperChanged();
    expect(fetchBg).not.toHaveBeenCalled();
    expect(bg).toBe("data:old");
  });
});

describe("overlayAlpha", () => {
  it("full_opacity_keeps_the_original_overlay", () => {
    expect(overlayAlpha(100)).toBeCloseTo(0.46, 5);
  });
  it("zero_gives_a_solid_overlay_and_values_are_clamped", () => {
    expect(overlayAlpha(0)).toBe(1);
    expect(overlayAlpha(-30)).toBe(1);
    expect(overlayAlpha(900)).toBeCloseTo(0.46, 5);
    expect(overlayAlpha(Number.NaN)).toBeCloseTo(0.46, 5);
  });
});

describe("glass mode helpers", () => {
  it("native_mode_gets_the_native_class", () => {
    expect(dockClass("native")).toBe("native");
  });
  it("image_and_solid_have_no_class", () => {
    expect(dockClass("image")).toBe("");
    expect(dockClass("solid")).toBe("");
  });
  it("solid_ignores_the_opacity_setting", () => {
    expect(overlayAlphaFor("solid", 0)).toBeCloseTo(overlayAlpha(100), 5);
    expect(overlayAlphaFor("solid", 40)).toBeCloseTo(overlayAlpha(100), 5);
  });
  it("image_and_native_follow_the_opacity_setting", () => {
    expect(overlayAlphaFor("native", 0)).toBeCloseTo(overlayAlpha(0), 5);
    expect(overlayAlphaFor("native", 50)).toBeCloseTo(overlayAlpha(50), 5);
    expect(overlayAlphaFor("image", 0)).toBeCloseTo(overlayAlpha(0), 5);
  });
});
