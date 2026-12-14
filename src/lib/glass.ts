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
