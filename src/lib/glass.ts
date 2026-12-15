/** Glass background: rebuilt on show and on wallpaper change; only the newest answer is applied,
 *  and a failed build while shown falls back to solid. A change while hidden waits for the next show. */
export function createGlass(fetchBg: () => Promise<string | null>, set: (v: string | null) => void, isVisible: () => Promise<boolean>) {
  let req = 0;
  async function refresh() {
    const id = ++req;
    const v = await fetchBg().catch(() => null);
    if (id === req) set(v);
  }
  async function wallpaperChanged() {
    if (await isVisible().catch(() => false)) await refresh();
  }
  return { refresh, wallpaperChanged };
}

export type GlassMode = "image" | "native" | "solid";

/** Alpha of the dark layer over the wallpaper: 100 (the default) is today's 0.46, 0 is solid. */
export function overlayAlpha(opacity: number): number {
  const v = Number.isFinite(opacity) ? Math.min(100, Math.max(0, opacity)) : 100;
  return 1 - 0.54 * (v / 100);
}

/** Extra CSS class on `.dock` for native OS glass. */
export function dockClass(mode: GlassMode): string {
  return mode === "native" ? "native" : "";
}

/** Overlay alpha for a given glass mode: solid ignores the opacity slider. */
export function overlayAlphaFor(mode: GlassMode, opacity: number): number {
  return mode === "solid" ? overlayAlpha(100) : overlayAlpha(opacity);
}
