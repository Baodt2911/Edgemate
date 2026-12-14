import { describe, it, expect, vi } from "vitest";
import { createGlass } from "./glass";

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
